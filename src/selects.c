#include "selects.h"

void
gbk_select_free (GbkSelect *sel)
{
  g_free (sel->dir);
  g_ptr_array_unref (sel->names);
  g_free (sel);
}

static void
select_free (void *sel)
{
  gbk_select_free (sel);
}

static GbkSelect *
folder (GPtrArray *out, const char *dir)
{
  for (guint i = 0; i < out->len; i++)
    {
      GbkSelect *sel = g_ptr_array_index (out, i);
      if (strcmp (sel->dir, dir) == 0)
        return sel;
    }
  GbkSelect *sel = g_new0 (GbkSelect, 1);
  sel->dir = g_strdup (dir);
  sel->names = g_ptr_array_new_with_free_func (g_free);
  g_ptr_array_add (out, sel);
  return sel;
}

static bool
has_name (const GPtrArray *names, const char *name)
{
  for (guint i = 0; i < names->len; i++)
    if (strcmp (g_ptr_array_index (names, i), name) == 0)
      return true;
  return false;
}

GPtrArray *
gbk_selects_parse (const char *const *args, int n, const char *cwd, GError **error)
{
  g_autoptr (GPtrArray) out = g_ptr_array_new_with_free_func (select_free);
  for (int i = 0; i < n; i++)
    {
      g_autofree char *path = nullptr;
      if (g_str_has_prefix (args[i], "file:"))
        {
          g_autofree char *host = nullptr;
          path = g_filename_from_uri (args[i], &host, nullptr);
          /* No host, or this machine by name. */
          if (path != nullptr && host != nullptr && g_ascii_strcasecmp (host, "localhost") != 0
              && g_ascii_strcasecmp (host, g_get_host_name ()) != 0)
            g_clear_pointer (&path, g_free);
          if (path == nullptr)
            {
              g_set_error (error, G_IO_ERROR, G_IO_ERROR_INVALID_ARGUMENT,
                           "not a file on this machine: %s", args[i]);
              return nullptr;
            }
        }
      else if (args[i][0] == '\0')
        {
          g_set_error_literal (error, G_IO_ERROR, G_IO_ERROR_INVALID_ARGUMENT, "an empty path");
          return nullptr;
        }
      else
        path = g_strdup (args[i]);
      g_autofree char *canon = g_canonicalize_filename (path, cwd);
      if (strcmp (canon, "/") == 0)
        {
          folder (out, "/");
          continue;
        }
      g_autofree char *dir = g_path_get_dirname (canon);
      g_autofree char *name = g_path_get_basename (canon);
      GbkSelect *sel = folder (out, dir);
      if (!has_name (sel->names, name))
        g_ptr_array_add (sel->names, g_steal_pointer (&name));
    }
  return g_steal_pointer (&out);
}
