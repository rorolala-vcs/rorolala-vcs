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
      GtkWidget *check;

      if (strcmp(kPreferenceEntries[entry].section,
                 kPreferenceSections[section].key) != 0) {
        continue;
      }

      check = gtk_check_button_new_with_label(kPreferenceEntries[entry].key);
      gtk_widget_set_margin_start(check, 16);
      gtk_widget_set_margin_end(check, 8);
      gtk_widget_set_tooltip_text(check, kPreferenceEntries[entry].description);
      g_object_set_data(G_OBJECT(check), "preference-entry",
                        GINT_TO_POINTER((gint)(entry + 1)));
      gtk_check_button_set_active(GTK_CHECK_BUTTON(check),
                                  value_is_true(kPreferenceEntries[entry].key));
      g_signal_connect(check, "toggled", G_CALLBACK(on_toggled), NULL);

      gtk_box_append(GTK_BOX(g_list), check);
      gtk_box_append(GTK_BOX(g_list),
                     description_label(kPreferenceEntries[entry].description));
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
