#include "preferences.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "process.h"

/* A copy of `length` bytes of `text`, as a string. */
static char *dup_bytes(const char *text, size_t length) {
  char *copy = (char *)malloc(length + 1);

  if (!copy) {
    return NULL;
  }
  memcpy(copy, text, length);
  copy[length] = '\0';
  return copy;
}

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
    free(values->items[i].key);
    free(values->items[i].value);
  }
  free(values->items);
  preferences_init(values);
}

static BOOL append_value(PreferenceValues *values, const char *key,
                         const char *value) {
  PreferenceValue *grown = (PreferenceValue *)realloc(
      values->items, (values->count + 1) * sizeof(PreferenceValue));

  if (!grown) {
    return FALSE;
  }
  values->items = grown;

  values->items[values->count].key = dup_bytes(key, strlen(key));
  values->items[values->count].value = dup_bytes(value, strlen(value));
  if (!values->items[values->count].key ||
      !values->items[values->count].value) {
    free(values->items[values->count].key);
    free(values->items[values->count].value);
    return FALSE;
  }

  ++values->count;
  return TRUE;
}

static BOOL output_is_empty(const ProcessResult *result) {
  size_t i;

  for (i = 0; i < result->output_len; ++i) {
    char ch = result->output[i];
    if (ch != ' ' && ch != '\t' && ch != '\r' && ch != '\n') {
      return FALSE;
    }
  }
  return TRUE;
}

static void message_from_result(WCHAR *message, size_t cap, const WCHAR *prefix,
                                const ProcessResult *result) {
  WCHAR *wide;

  if (!message || cap == 0) {
    return;
  }

  if (output_is_empty(result)) {
    _snwprintf_s(message, cap, _TRUNCATE, L"%s (exit code %lu)", prefix,
                 (unsigned long)result->exit_code);
    return;
  }

  wide = process_output_wide(result);
  if (!wide) {
    str_copy(message, cap, prefix);
    return;
  }

  str_trim(wide);
  str_copy(message, cap, wide);
  free(wide);
}

const char *preferences_find(const PreferenceValues *values, const char *key) {
  size_t i;

  for (i = 0; i < values->count; ++i) {
    if (strcmp(values->items[i].key, key) == 0) {
      return values->items[i].value;
    }
  }
  return NULL;
}

BOOL preferences_load(const WCHAR *daemon_exe, PreferenceValues *values,
                      WCHAR *error, size_t error_cap) {
  CmdLine args;
  ProcessResult result;
  size_t offset = 0;
  BOOL ok = FALSE;

  preferences_free(values);
  if (error && error_cap) {
    error[0] = L'\0';
  }

  cmd_init(&args);
  if (!cmd_add(&args, L"cfg") || !cmd_add(&args, L"--format") ||
      !cmd_add(&args, L"{{ preferences.key }}|{{ preferences.value }}")) {
    cmd_free(&args);
    if (error && error_cap) {
      str_copy(error, error_cap, L"Out of memory.");
    }
    return FALSE;
  }

  process_result_init(&result);
  if (!run_process(daemon_exe, args.text.data, NULL, &result, error,
                   error_cap)) {
    cmd_free(&args);
    return FALSE;
  }
  cmd_free(&args);

  if (result.exit_code != 0) {
    message_from_result(error, error_cap, L"rola-daemon cfg failed", &result);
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
      char *key = dup_bytes(line, key_length);
      char *value = dup_bytes(bar + 1, length - key_length - 1);

      if (!key || !value || !append_value(values, key, value)) {
        free(key);
        free(value);
        preferences_free(values);
        if (error && error_cap) {
          str_copy(error, error_cap, L"Out of memory.");
        }
        process_result_free(&result);
        return FALSE;
      }
      free(key);
      free(value);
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

BOOL preferences_set(const WCHAR *daemon_exe, const char *key, BOOL value,
                     WCHAR *message, size_t message_cap) {
  return preferences_set_text(daemon_exe, key, value ? "true" : "false",
                              message, message_cap);
}

BOOL preferences_set_text(const WCHAR *daemon_exe, const char *key,
                          const char *value, WCHAR *message,
                          size_t message_cap) {
  CmdLine args;
  ProcessResult result;
  WCHAR *wide_key;
  WCHAR *wide_value;
  BOOL ok;

  wide_key = utf8_to_wide(key);
  wide_value = utf8_to_wide(value ? value : "");
  if (!wide_key || !wide_value) {
    free(wide_key);
    free(wide_value);
    if (message && message_cap) {
      str_copy(message, message_cap, L"Out of memory.");
    }
    return FALSE;
  }

  cmd_init(&args);
  if (!cmd_add(&args, L"cfg") || !cmd_add(&args, wide_key) ||
      !cmd_add(&args, wide_value)) {
    cmd_free(&args);
    free(wide_key);
    free(wide_value);
    if (message && message_cap) {
      str_copy(message, message_cap, L"Out of memory.");
    }
    return FALSE;
  }
  free(wide_key);
  free(wide_value);

  process_result_init(&result);
  if (!run_process(daemon_exe, args.text.data, NULL, &result, message,
                   message_cap)) {
    cmd_free(&args);
    return FALSE;
  }
  cmd_free(&args);

  ok = result.exit_code == 0;
  message_from_result(message, message_cap,
                      ok ? L"Updated." : L"rola-daemon cfg failed", &result);
  process_result_free(&result);
  return ok;
}
