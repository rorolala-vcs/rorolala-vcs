#include "ui.h"

#include <commctrl.h>
#include <stdlib.h>
#include <string.h>

#include "preferences.generated.h"
#include "preferences.h"
#include "resource.h"

static HWND g_page;
static HWND g_tree;
static HWND g_description;
static PreferenceValues g_values;
/* Set while the tree is being filled, so the state changes it makes are not
   taken for a person's. */
static BOOL g_loading;

/* The tree draws a section as a row without a check box, and names it with a
   negative number; a key is a positive number, one more than its index. */
static long entry_of(HTREEITEM item) {
  TVITEMW info;
  ZeroMemory(&info, sizeof(info));
  info.mask = TVIF_PARAM;
  info.hItem = item;

  if (!TreeView_GetItem(g_tree, &info) || info.lParam <= 0) {
    return -1;
  }
  return (long)(info.lParam - 1);
}

static long section_of(HTREEITEM item) {
  TVITEMW info;
  ZeroMemory(&info, sizeof(info));
  info.mask = TVIF_PARAM;
  info.hItem = item;

  if (!TreeView_GetItem(g_tree, &info) || info.lParam >= 0) {
    return -1;
  }
  return (long)(-info.lParam) - 1;
}

static BOOL is_checked(HTREEITEM item) {
  TVITEMW info;
  ZeroMemory(&info, sizeof(info));
  info.mask = TVIF_STATE;
  info.stateMask = TVIS_STATEIMAGEMASK;
  info.hItem = item;

  if (!TreeView_GetItem(g_tree, &info)) {
    return FALSE;
  }
  return ((info.state >> 12) & 0xF) == 2;
}

static void set_item_state(HTREEITEM item, int image, BOOL bold) {
  TVITEMW info;

  ZeroMemory(&info, sizeof(info));
  info.mask = TVIF_STATE;
  info.stateMask = TVIS_STATEIMAGEMASK | TVIS_BOLD;
  info.state = INDEXTOSTATEIMAGEMASK(image) | (bold ? TVIS_BOLD : 0);
  info.hItem = item;

  (void)SendMessageW(g_tree, TVM_SETITEMW, 0, (LPARAM)&info);
}

static void set_checked(HTREEITEM item, BOOL checked) {
  set_item_state(item, checked ? 2 : 1, FALSE);
}

static HTREEITEM insert_item(HTREEITEM parent, const WCHAR *text, LPARAM data,
                             int image) {
  TVINSERTSTRUCTW insert;
  HTREEITEM item;

  ZeroMemory(&insert, sizeof(insert));
  insert.hParent = parent;
  insert.hInsertAfter = TVI_LAST;
  insert.item.mask = TVIF_TEXT | TVIF_PARAM | TVIF_STATE;
  insert.item.stateMask = TVIS_STATEIMAGEMASK;
  insert.item.state = INDEXTOSTATEIMAGEMASK(image);
  insert.item.pszText = (LPWSTR)text;
  insert.item.lParam = data;

  item = (HTREEITEM)SendMessageW(g_tree, TVM_INSERTITEMW, 0,
                                 (LPARAM)&insert);

  /* A section is inserted with no state image, and the control puts the
     unchecked one there instead: the empty image has to be set once the item is
     in the tree, and the section is written in bold while it is set. */
  if (item && image == 0) {
    set_item_state(item, 0, TRUE);
  }

  return item;
}

static BOOL value_is_true(const char *key) {
  const char *value = preferences_find(&g_values, key);

  return value && strcmp(value, "true") == 0;
}

/* A listing's value is kept in step with what was written, so the next change
   is compared with what the daemon now holds rather than with what it held
   before. */
static void remember_value(const char *key, const char *text) {
  size_t length;
  char *copy;
  size_t i;

  length = strlen(text);
  copy = (char *)malloc(length + 1);
  if (!copy) {
    return;
  }
  memcpy(copy, text, length + 1);

  for (i = 0; i < g_values.count; ++i) {
    if (strcmp(g_values.items[i].key, key) == 0) {
      free(g_values.items[i].value);
      g_values.items[i].value = copy;
      return;
    }
  }
  free(copy);
}

static void update_description(HTREEITEM item) {
  const char *text = NULL;
  long index;
  WCHAR *wide;

  if (!item) {
    SetWindowTextW(g_description, L"");
    return;
  }

  index = entry_of(item);
  if (index >= 0 && (size_t)index < PREFERENCE_ENTRY_COUNT) {
    text = kPreferenceEntries[index].description;
  } else {
    index = section_of(item);
    if (index >= 0 && (size_t)index < PREFERENCE_SECTION_COUNT) {
      text = kPreferenceSections[index].description;
    }
  }

  if (!text) {
    SetWindowTextW(g_description, L"");
    return;
  }

  wide = utf8_to_wide(text);
  SetWindowTextW(g_description, wide ? wide : L"");
  free(wide);
}

static void enable_checkboxes(void) {
  LONG_PTR style = GetWindowLongPtrW(g_tree, GWL_STYLE);

  /* The boxes are created by the control when the style is set, which is why
     this is done before the first item is inserted rather than in the
     resource. */
  SetWindowLongPtrW(g_tree, GWL_STYLE, style | TVS_CHECKBOXES);
  SetWindowPos(g_tree, NULL, 0, 0, 0, 0,
               SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
}

static void reload(BOOL report) {
  WCHAR error[4096];
  HTREEITEM first = NULL;
  size_t section;
  size_t entry;

  g_loading = TRUE;
  SendMessageW(g_tree, WM_SETREDRAW, FALSE, 0);
  TreeView_DeleteAllItems(g_tree);

  if (!preferences_load(g_app.daemon_exe, &g_values, error,
                        ARRAY_COUNT(error))) {
    SendMessageW(g_tree, WM_SETREDRAW, TRUE, 0);
    InvalidateRect(g_tree, NULL, TRUE);
    g_loading = FALSE;
    SetWindowTextW(g_description, L"");
    app_set_status(L"Could not read the preferences.");
    if (report) {
      show_error(g_page, L"Could not read the preferences:\r\n%s", error);
    }
    return;
  }

  for (section = 0; section < PREFERENCE_SECTION_COUNT; ++section) {
    WCHAR *title = utf8_to_wide(kPreferenceSections[section].key);
    HTREEITEM root =
        insert_item(TVI_ROOT, title ? title : L"", -((LPARAM)section + 1), 0);

    free(title);

    for (entry = 0; entry < PREFERENCE_ENTRY_COUNT; ++entry) {
      WCHAR *key;
      HTREEITEM child;

      if (strcmp(kPreferenceEntries[entry].section,
                 kPreferenceSections[section].key) != 0) {
        continue;
      }

      key = utf8_to_wide(kPreferenceEntries[entry].key);
      child = insert_item(root, key ? key : L"", (LPARAM)(entry + 1),
                          value_is_true(kPreferenceEntries[entry].key) ? 2 : 1);
      free(key);

      if (!first) {
        first = child;
      }
    }

    TreeView_Expand(g_tree, root, TVE_EXPAND);
  }

  SendMessageW(g_tree, WM_SETREDRAW, TRUE, 0);
  InvalidateRect(g_tree, NULL, TRUE);
  g_loading = FALSE;

  if (first) {
    TreeView_SelectItem(g_tree, first);
  }
  app_set_statusf(L"%llu preference(s) listed.",
                  (unsigned long long)PREFERENCE_ENTRY_COUNT);
}

void preferences_page_reload(void) { reload(FALSE); }

static void toggle(HTREEITEM item) {
  WCHAR message[4096];
  WCHAR *name;
  long entry;
  BOOL wanted;

  entry = entry_of(item);
  if (entry < 0 || (size_t)entry >= PREFERENCE_ENTRY_COUNT) {
    return;
  }

  wanted = is_checked(item);
  if (wanted == value_is_true(kPreferenceEntries[entry].key)) {
    return;
  }

  if (preferences_set(g_app.daemon_exe, kPreferenceEntries[entry].key, wanted,
                      message, ARRAY_COUNT(message))) {
    remember_value(kPreferenceEntries[entry].key, wanted ? "true" : "false");
    name = utf8_to_wide(kPreferenceEntries[entry].key);
    app_set_statusf(L"Set %s to %s.", name ? name : L"",
                    wanted ? L"true" : L"false");
    free(name);
    return;
  }

  show_error(g_page, L"Could not change the preference:\r\n%s", message);
  app_set_status(L"The preference was not changed.");

  /* The box is put back where it was, which is the value the daemon still
     holds. The change that makes is not one to act on. */
  g_loading = TRUE;
  set_checked(item, !wanted);
  g_loading = FALSE;
}

static INT_PTR CALLBACK PreferencesPageProcImpl(HWND dialog, UINT message,
                                                WPARAM wparam, LPARAM lparam) {
  INT_PTR themed;

  if (theme_message(dialog, message, wparam, lparam, &themed)) {
    return themed;
  }

  switch (message) {
  case WM_INITDIALOG:
    g_page = dialog;
    g_tree = GetDlgItem(dialog, IDC_PREF_TREE);
    g_description = GetDlgItem(dialog, IDC_PREF_DESC);
    preferences_init(&g_values);
    enable_checkboxes();
    reload(FALSE);
    /* The check boxes are made after the theme was first applied, so the tree's
       colours are set once more with them in place. */
    theme_apply(dialog);
    return TRUE;

  case WM_COMMAND:
    if (LOWORD(wparam) == IDC_PREF_REFRESH) {
      reload(TRUE);
      return TRUE;
    }
    return FALSE;

  case WM_NOTIFY: {
    NMHDR *header = (NMHDR *)lparam;

    if (header->idFrom != IDC_PREF_TREE) {
      return FALSE;
    }

    switch (header->code) {
    case TVN_ITEMCHANGED: {
      NMTVITEMCHANGE *change = (NMTVITEMCHANGE *)lparam;

      if (!g_loading && (change->uChanged & TVIF_STATE) != 0 &&
          ((change->uStateNew ^ change->uStateOld) & TVIS_STATEIMAGEMASK) !=
              0) {
        toggle(change->hItem);
      }
      return TRUE;
    }

    case TVN_SELCHANGED: {
      NMTREEVIEWW *change = (NMTREEVIEWW *)lparam;

      update_description(change->itemNew.hItem);
      return TRUE;
    }

    default:
      return FALSE;
    }
  }

  case WM_DESTROY:
    preferences_free(&g_values);
    g_page = NULL;
    g_tree = NULL;
    g_description = NULL;
    return TRUE;

  default:
    return FALSE;
  }
}

INT_PTR CALLBACK PreferencesPageProc(HWND dialog, UINT message, WPARAM wparam,
                                     LPARAM lparam) {
  return PreferencesPageProcImpl(dialog, message, wparam, lparam);
}
