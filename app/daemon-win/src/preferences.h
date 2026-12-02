#pragma once

#include <windows.h>

#include "util.h"

/* One key of the preference file and the value in force, as `rola-daemon cfg`
   writes them. The strings are UTF-8 and owned by the list. */
typedef struct PreferenceValue {
  char *key;
  char *value;
} PreferenceValue;

typedef struct PreferenceValues {
  PreferenceValue *items;
  size_t count;
} PreferenceValues;

void preferences_init(PreferenceValues *values);
void preferences_free(PreferenceValues *values);

/* Reads every preference as `key|value`, one a line. Returns FALSE and fills
   `error` when the command could not be run or did not succeed. */
BOOL preferences_load(const WCHAR *daemon_exe, PreferenceValues *values,
                      WCHAR *error, size_t error_cap);

/* The value in force for `key`, or NULL when the listing did not hold it. */
const char *preferences_find(const PreferenceValues *values, const char *key);

/* Writes `value` into `key` through `rola-daemon cfg`. A refusal is the
   command's own words, put in `message`. */
BOOL preferences_set(const WCHAR *daemon_exe, const char *key, BOOL value,
                     WCHAR *message, size_t message_cap);

/* Writes `value` into `key` through `rola-daemon cfg`. A refusal is the
   command's own words, put in `message`. */
BOOL preferences_set_text(const WCHAR *daemon_exe, const char *key,
                          const char *value, WCHAR *message,
                          size_t message_cap);
