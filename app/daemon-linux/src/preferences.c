#include "preferences.h"

#include <string.h>

#include "process.h"
#include "util.h"

void preferences_init(PreferenceValues *values) {
  values->items = NULL;
  values->count = 0;
}

void preferences_free(PreferenceValues *values) {
  size_t i;

  if (!values->items) {
    values->count = 0;
    return;
  }

  for (i = 0; i < values->count; ++i) {
    g_free(values->items[i].key);
    g_free(values->items[i].value);
  }
  g_free(values->items);
  preferences_init(values);
}

static gboolean append_value(PreferenceValues *values, const char *key,
                             const char *value) {
  PreferenceValue *items;

  items = g_try_renew(PreferenceValue, values->items, values->count + 1);
  if (!items) {
    return FALSE;
  }
  values->items = items;

  values->items[values->count].key = g_strdup(key);
  values->items[values->count].value = g_strdup(value);

  if (!values->items[values->count].key ||
      !values->items[values->count].value) {
    g_free(values->items[values->count].key);
    g_free(values->items[values->count].value);
    return FALSE;
  }

  ++values->count;
  return TRUE;
}

static gboolean output_is_empty(const ProcessResult *result) {
  size_t i;

  for (i = 0; i < result->output_len; ++i) {
    char ch = result->output[i];
    if (ch != ' ' && ch != '\t' && ch != '\r' && ch != '\n') {
      return FALSE;
    }
  }
  return TRUE;
}

static void message_from_result(char *message, size_t cap, const char *prefix,
                                const ProcessResult *result) {
  char *text;
  char *trimmed;

  if (!message || cap == 0) {
    return;
  }

  if (output_is_empty(result)) {
    g_snprintf(message, cap, "%s (exit code %d)", prefix, result->exit_code);
    return;
  }

  text = g_strndup(result->output, result->output_len);
  trimmed = str_trim(text);
  str_copy(message, cap, trimmed);
  g_free(text);
}

const char *preferences_find(const PreferenceValues *values, const char *key) {
  size_t i;

  for (i = 0; i < values->count; ++i) {
    if (g_strcmp0(values->items[i].key, key) == 0) {
      return values->items[i].value;
    }
  }
  return NULL;
}

gboolean preferences_load(const char *daemon_exe, PreferenceValues *values,
                          char *error, size_t error_cap) {
  CmdLine args;
  ProcessResult result;
  size_t offset = 0;
  gboolean ok = FALSE;

  preferences_free(values);
  if (error && error_cap) {
    error[0] = '\0';
  }

  cmd_init(&args);
  (void)cmd_add(&args, "cfg");
  (void)cmd_add(&args, "--format");
  (void)cmd_add(&args, "{{ preferences.key }}|{{ preferences.value }}");

  process_result_init(&result);
  if (!run_process(daemon_exe, &args, NULL, &result, error, error_cap)) {
    cmd_free(&args);
    return FALSE;
  }
  cmd_free(&args);

  if (result.exit_code != 0) {
    message_from_result(error, error_cap, "rola-daemon cfg failed", &result);
    process_result_free(&result);
    return FALSE;
  }

  while (offset < result.output_len) {
    const char *line = result.output + offset;
    const char *newline =
        (const char *)memchr(line, '\n', result.output_len - offset);
    size_t length =
        newline ? (size_t)(newline - line) : result.output_len - offset;
    const char *bar;

    while (length > 0 &&
           (line[length - 1] == '\r' || line[length - 1] == ' ')) {
      --length;
    }

    /* The key names a preference and never holds the separator, so the first
       one is the whole of it and the value is the rest. */
    bar = (const char *)memchr(line, '|', length);
    if (bar && bar > line) {
      size_t key_length = (size_t)(bar - line);
      char *key = g_strndup(line, key_length);
      char *value = g_strndup(bar + 1, length - key_length - 1);

      if (!key || !value || !append_value(values, key, value)) {
        g_free(key);
        g_free(value);
        preferences_free(values);
        if (error && error_cap) {
          str_copy(error, error_cap, "Out of memory.");
        }
        process_result_free(&result);
        return FALSE;
      }
      g_free(key);
      g_free(value);
    }

    if (!newline) {
      break;
    }
    offset = (size_t)(newline - result.output) + 1;
  }

  ok = TRUE;
  process_result_free(&result);
  return ok;
}

gboolean preferences_set(const char *daemon_exe, const char *key,
                         gboolean value, char *message, size_t message_cap) {
  return preferences_set_text(daemon_exe, key, value ? "true" : "false",
                              message, message_cap);
}

gboolean preferences_set_text(const char *daemon_exe, const char *key,
                              const char *value, char *message,
                              size_t message_cap) {
  CmdLine args;
  ProcessResult result;
  gboolean ok;

  cmd_init(&args);
  (void)cmd_add(&args, "cfg");
  (void)cmd_add(&args, key);
  (void)cmd_add(&args, value ? value : "");

  process_result_init(&result);
  if (!run_process(daemon_exe, &args, NULL, &result, message, message_cap)) {
    cmd_free(&args);
    return FALSE;
  }
  cmd_free(&args);

  ok = result.exit_code == 0;
  message_from_result(message, message_cap,
                      ok ? "Updated." : "rola-daemon cfg failed", &result);
  process_result_free(&result);
  return ok;
}
