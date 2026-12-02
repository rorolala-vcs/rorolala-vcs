#include "ui.h"

#include <string.h>

#include "preferences.generated.h"
#include "preferences.h"

static GtkWidget *g_list;
static PreferenceValues g_values;
/* Set while the list is being filled, so the changes it makes are not taken
   for a person's. */
static gboolean g_loading;

static gboolean value_is_true(const char *key) {
  const char *value = preferences_find(&g_values, key);

  return value && strcmp(value, "true") == 0;
}

static void remember_value(const char *key, const char *text) {
  size_t i;

  for (i = 0; i < g_values.count; ++i) {
    if (g_strcmp0(g_values.items[i].key, key) == 0) {
      char *copy = g_strdup(text);

      if (!copy) {
        return;
      }
      g_free(g_values.items[i].value);
      g_values.items[i].value = copy;
      return;
    }
  }
}

static void on_toggled(GtkCheckButton *button, gpointer user_data) {
  char message[4096];
  const char *current;
  gboolean current_value;
  gboolean wanted;
  gint index;

  (void)user_data;

  if (g_loading) {
    return;
  }

  index =
      GPOINTER_TO_INT(g_object_get_data(G_OBJECT(button), "preference-entry")) -
      1;
  if (index < 0 || (size_t)index >= PREFERENCE_ENTRY_COUNT) {
    return;
  }

  wanted = gtk_check_button_get_active(button);
  current = preferences_find(&g_values, kPreferenceEntries[index].key);
  current_value = current && strcmp(current, "true") == 0;
  if (wanted == current_value) {
    return;
  }

  if (!preferences_set(g_app.daemon_exe, kPreferenceEntries[index].key, wanted,
                       message, sizeof(message))) {
    show_error(GTK_WINDOW(g_app.main), "Could not change the preference:\n%s",
               message);
    app_set_status("The preference was not changed.");

    /* The box is put back where it was, which is the value the daemon still
       holds. The change that makes is not one to act on. */
    g_loading = TRUE;
    gtk_check_button_set_active(button, !wanted);
    g_loading = FALSE;
    return;
  }

  remember_value(kPreferenceEntries[index].key, wanted ? "true" : "false");
  app_set_statusf("Set %s to %s.", kPreferenceEntries[index].key,
                  wanted ? "true" : "false");
}

static void apply_text(gint index, const char *text) {
  const PreferenceEntry *entry;
  char message[4096];

  if (g_loading) {
    return;
  }

  if (index < 0 || (size_t)index >= PREFERENCE_ENTRY_COUNT) {
    return;
  }

  entry = &kPreferenceEntries[index];
  if (g_strcmp0(preferences_find(&g_values, entry->key), text) == 0) {
    return;
  }

  if (!preferences_set_text(g_app.daemon_exe, entry->key, text, message,
                            sizeof(message))) {
    show_error(GTK_WINDOW(g_app.main), "Could not change the preference:\n%s",
               message);
    app_set_status("The preference was not changed.");
    return;
  }

  remember_value(entry->key, text);
  app_set_statusf("Set %s to %s.", entry->key, text);
}

static void on_text_activate(GtkEntry *entry, gpointer user_data) {
  gint index =
      GPOINTER_TO_INT(g_object_get_data(G_OBJECT(entry), "preference-entry")) -
      1;

  (void)user_data;
  apply_text(index, gtk_editable_get_text(GTK_EDITABLE(entry)));
}

static void on_text_leave(GtkEventControllerFocus *controller,
                          gpointer user_data) {
  GtkWidget *entry = user_data;
  gint index =
      GPOINTER_TO_INT(g_object_get_data(G_OBJECT(entry), "preference-entry")) -
      1;

  (void)controller;
  apply_text(index, gtk_editable_get_text(GTK_EDITABLE(entry)));
}

static void on_spin_changed(GtkSpinButton *spin, gpointer user_data) {
  const PreferenceEntry *entry;
  gchar text[64];
  gint index;

  (void)user_data;

  if (g_loading) {
    return;
  }

  index =
      GPOINTER_TO_INT(g_object_get_data(G_OBJECT(spin), "preference-entry")) -
      1;
  if (index < 0 || (size_t)index >= PREFERENCE_ENTRY_COUNT) {
    return;
  }

  entry = &kPreferenceEntries[index];
  if (entry->integer) {
    g_snprintf(text, sizeof(text), "%.0f",
               gtk_spin_button_get_value(spin));
  } else {
    g_snprintf(text, sizeof(text), "%.17g",
               gtk_spin_button_get_value(spin));
  }
  apply_text(index, text);
}

typedef struct BrowseRequest {
  gint index;
  GtkWidget *entry;
  gboolean file;
} BrowseRequest;

static void on_browse_finished(GObject *source, GAsyncResult *result,
                               gpointer user_data) {
  BrowseRequest *request = user_data;
  GError *error = NULL;
  GFile *file =
      request->file
          ? gtk_file_dialog_open_finish(GTK_FILE_DIALOG(source), result, &error)
          : gtk_file_dialog_select_folder_finish(GTK_FILE_DIALOG(source),
                                                 result, &error);

  if (file) {
    char *path = g_file_get_path(file);

    if (path) {
      gtk_editable_set_text(GTK_EDITABLE(request->entry), path);
      apply_text(request->index, path);
      g_free(path);
    }
    g_object_unref(file);
  }

  if (error) {
    g_error_free(error);
  }

  g_object_unref(source);
  g_free(request);
}

static void on_browse(GtkButton *button, gpointer user_data) {
  GtkFileDialog *dialog;
  BrowseRequest *request;
  GtkWidget *entry;
  gint index;

  (void)user_data;

  index =
      GPOINTER_TO_INT(g_object_get_data(G_OBJECT(button), "preference-entry")) -
      1;
  if (index < 0 || (size_t)index >= PREFERENCE_ENTRY_COUNT) {
    return;
  }

  entry = g_object_get_data(G_OBJECT(button), "preference-target");
  request = g_new0(BrowseRequest, 1);
  request->index = index;
  request->entry = entry;
  request->file = kPreferenceEntries[index].editor == PREFERENCE_EDITOR_FILE;

  dialog = gtk_file_dialog_new();
  gtk_file_dialog_set_title(dialog, request->file ? "Choose a file"
                                                  : "Choose a directory");
  gtk_file_dialog_set_modal(dialog, TRUE);

  if (request->file) {
    gtk_file_dialog_open(dialog, GTK_WINDOW(g_app.main), NULL,
                         on_browse_finished, request);
  } else {
    gtk_file_dialog_select_folder(dialog, GTK_WINDOW(g_app.main), NULL,
                                  on_browse_finished, request);
  }
}

static void on_refresh(GtkButton *button, gpointer user_data) {
  (void)button;
  (void)user_data;

  preferences_page_reload();
}

static GtkWidget *section_label(const char *text) {
  GtkWidget *label = gtk_label_new(text);
  PangoAttrList *attributes = pango_attr_list_new();

  pango_attr_list_insert(attributes, pango_attr_weight_new(PANGO_WEIGHT_BOLD));
  gtk_label_set_attributes(GTK_LABEL(label), attributes);
  pango_attr_list_unref(attributes);

  gtk_label_set_xalign(GTK_LABEL(label), 0.0f);
  gtk_widget_set_margin_start(label, 8);
  gtk_widget_set_margin_end(label, 8);
  gtk_widget_set_margin_top(label, 10);
  gtk_widget_set_margin_bottom(label, 2);

  return label;
}

static GtkWidget *description_label(const char *text) {
  GtkWidget *label = gtk_label_new(text);

  gtk_label_set_xalign(GTK_LABEL(label), 0.0f);
  gtk_label_set_wrap(GTK_LABEL(label), TRUE);
  gtk_widget_add_css_class(label, "dim-label");
  gtk_widget_set_margin_start(label, 32);
  gtk_widget_set_margin_end(label, 8);
  gtk_widget_set_margin_bottom(label, 6);

  return label;
}

static void clear_list(void) {
  GtkWidget *child;

  while ((child = gtk_widget_get_first_child(g_list)) != NULL) {
    gtk_box_remove(GTK_BOX(g_list), child);
  }
}

static void rebuild(gboolean report) {
  char error[4096];
  size_t section;
  size_t entry;

  g_loading = TRUE;
  clear_list();

  if (!preferences_load(g_app.daemon_exe, &g_values, error, sizeof(error))) {
    app_set_status("Could not read the preferences.");
    if (report) {
      show_error(GTK_WINDOW(g_app.main), "Could not read the preferences:\n%s",
                 error);
    }
    g_loading = FALSE;
    return;
  }

  for (section = 0; section < PREFERENCE_SECTION_COUNT; ++section) {
    gtk_box_append(GTK_BOX(g_list),
                   section_label(kPreferenceSections[section].key));

    for (entry = 0; entry < PREFERENCE_ENTRY_COUNT; ++entry) {
      const PreferenceEntry *preference = &kPreferenceEntries[entry];
      const char *value;

      if (strcmp(preference->section, kPreferenceSections[section].key) != 0) {
        continue;
      }

      value = preferences_find(&g_values, preference->key);

      if (preference->kind == PREFERENCE_KIND_BOOL) {
        GtkWidget *check =
            gtk_check_button_new_with_label(preference->key);

        gtk_widget_set_margin_start(check, 16);
        gtk_widget_set_margin_end(check, 8);
        gtk_widget_set_tooltip_text(check, preference->description);
        g_object_set_data(G_OBJECT(check), "preference-entry",
                          GINT_TO_POINTER((gint)(entry + 1)));
        gtk_check_button_set_active(GTK_CHECK_BUTTON(check),
                                    value_is_true(preference->key));
        g_signal_connect(check, "toggled", G_CALLBACK(on_toggled), NULL);
        gtk_box_append(GTK_BOX(g_list), check);
      } else {
        GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
        GtkWidget *label = gtk_label_new(preference->key);

        gtk_label_set_xalign(GTK_LABEL(label), 0.0f);
        gtk_widget_set_size_request(label, 220, -1);
        gtk_widget_set_margin_start(row, 16);
        gtk_widget_set_margin_end(row, 8);
        gtk_widget_set_tooltip_text(row, preference->description);
        gtk_box_append(GTK_BOX(row), label);

        if (preference->kind == PREFERENCE_KIND_INTEGER ||
            preference->kind == PREFERENCE_KIND_DECIMAL) {
          GtkWidget *spin = gtk_spin_button_new_with_range(
              preference->minimum, preference->maximum,
              preference->integer ? 1.0 : 0.1);

          gtk_spin_button_set_digits(GTK_SPIN_BUTTON(spin),
                                     preference->integer ? 0 : 6);
          gtk_spin_button_set_value(
              GTK_SPIN_BUTTON(spin),
              value ? g_ascii_strtod(value, NULL) : preference->minimum);
          g_object_set_data(G_OBJECT(spin), "preference-entry",
                            GINT_TO_POINTER((gint)(entry + 1)));
          g_signal_connect(spin, "value-changed",
                           G_CALLBACK(on_spin_changed), NULL);
          gtk_widget_set_hexpand(spin, TRUE);
          gtk_box_append(GTK_BOX(row), spin);
        } else {
          GtkWidget *text = gtk_entry_new();

          gtk_editable_set_text(GTK_EDITABLE(text), value ? value : "");
          g_object_set_data(G_OBJECT(text), "preference-entry",
                            GINT_TO_POINTER((gint)(entry + 1)));
          g_signal_connect(text, "activate", G_CALLBACK(on_text_activate),
                           NULL);
          GtkEventController *focus = gtk_event_controller_focus_new();

          g_signal_connect(focus, "leave", G_CALLBACK(on_text_leave), text);
          gtk_widget_add_controller(text, focus);
          gtk_widget_set_hexpand(text, TRUE);
          gtk_box_append(GTK_BOX(row), text);

          if (preference->editor != PREFERENCE_EDITOR_TEXT) {
            GtkWidget *browse = gtk_button_new_with_label("Browse...");

            g_object_set_data(G_OBJECT(browse), "preference-entry",
                              GINT_TO_POINTER((gint)(entry + 1)));
            g_object_set_data(G_OBJECT(browse), "preference-target", text);
            g_signal_connect(browse, "clicked", G_CALLBACK(on_browse), NULL);
            gtk_box_append(GTK_BOX(row), browse);
          }
        }

        gtk_box_append(GTK_BOX(g_list), row);
      }

      gtk_box_append(GTK_BOX(g_list),
                     description_label(preference->description));
    }
  }

  g_loading = FALSE;
  app_set_statusf("%llu preference(s) listed.",
                  (unsigned long long)PREFERENCE_ENTRY_COUNT);
}

void preferences_page_reload(void) { rebuild(TRUE); }

GtkWidget *preferences_page_new(void) {
  GtkWidget *page = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
  GtkWidget *top = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
  GtkWidget *refresh = gtk_button_new_with_label("Refresh");
  GtkWidget *scrolled = gtk_scrolled_window_new();

  g_list = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);

  gtk_widget_set_margin_start(top, 8);
  gtk_widget_set_margin_end(top, 8);
  gtk_widget_set_margin_top(top, 8);
  gtk_widget_set_margin_bottom(top, 4);
  gtk_box_append(GTK_BOX(top), refresh);
  g_signal_connect(refresh, "clicked", G_CALLBACK(on_refresh), NULL);

  gtk_widget_set_margin_start(g_list, 8);
  gtk_widget_set_margin_end(g_list, 8);
  gtk_widget_set_margin_bottom(g_list, 8);

  gtk_scrolled_window_set_policy(GTK_SCROLLED_WINDOW(scrolled),
                                 GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
  gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(scrolled), g_list);
  gtk_widget_set_vexpand(scrolled, TRUE);

  gtk_box_append(GTK_BOX(page), top);
  gtk_box_append(GTK_BOX(page), scrolled);

  preferences_init(&g_values);
  rebuild(FALSE);

  return page;
}
