/* What Quoin decides without asking the system for anything, from the outside, for
 * tests/programs/logic.py: so that the C and the Rust version can be compared. Same lines as
 * crates/fs-driver's logic-driver. Never installed.
 *
 *   WHAT HEX HEX...  ->  "none", or "[word] [word]...", as Rust's escape_ascii writes bytes
 *
 * Places are typed as addresses: /path or host:/path. */
#include "cliptext.h"
#include "command.h"
#include "filetype.h"
#include "loc.h"
#include "menu.h"
#include "natsort.h"
#include "selects.h"

#include <stdio.h>

static void
say_bytes (const char *s, size_t len)
{
  fputs (" [", stdout);
  for (size_t i = 0; i < len; i++)
    {
      unsigned char c = (unsigned char) s[i];
      if (c == '\t')
        fputs ("\\t", stdout);
      else if (c == '\n')
        fputs ("\\n", stdout);
      else if (c == '\r')
        fputs ("\\r", stdout);
      else if (c == '\'' || c == '"' || c == '\\')
        printf ("\\%c", c);
      else if (c < 0x20 || c > 0x7e)
        printf ("\\x%02x", c);
      else
        putchar (c);
    }
  putchar (']');
}

static void
say (const char *_Nullable s)
{
  if (s == nullptr)
    fputs (" none", stdout);
  else
    say_bytes (s, strlen (s));
}

static void
say_owned (char *_Nullable s)
{
  say (s);
  g_free (s);
}

/* A canonical path. GLib keeps two slashes at the start, so that "//a" and "/a" are two places;
 * the Rust version has one, and that isn't what is compared. */
static void
say_path (const char *path)
{
  say (g_str_has_prefix (path, "//") ? path + 1 : path);
}

static void
yes (bool is)
{
  say (is ? "yes" : "no");
}

static void
say_paths (const GPtrArray *paths)
{
  for (guint i = 0; i < paths->len; i++)
    say (g_ptr_array_index (paths, i));
}

static GbkLoc *_Nullable place (const char *text)
{
  GbkAddress a;
  GbkLoc *loc = nullptr;
  if (!gbk_address_parse (text, &a))
    return nullptr;
  if (a.base == GBK_ADDRESS_ABSOLUTE)
    loc = a.host != nullptr ? gbk_loc_new_remote (a.host, a.path) : gbk_loc_new_local (a.path);
  gbk_address_clear (&a);
  return loc;
}

/* The words of a line, as bytes that end in a NUL. Those that weren't given are empty. */
typedef struct
{
  char *s[64];
  size_t len[64];
  size_t n;
} Args;

static bool
say_place (const Args *a)
{
  g_autoptr (GbkLoc) loc = place (a->s[0]);
  if (loc == nullptr)
    return false;
  g_autoptr (GbkLoc) parent = gbk_loc_parent (loc);
  say (gbk_loc_path (loc));
  say_owned (gbk_loc_name (loc));
  say_owned (gbk_loc_display_name (loc));
  say_owned (gbk_loc_display (loc));
  say_owned (gbk_loc_display (parent));
  return true;
}

static bool
say_two_places (const Args *a, bool join)
{
  g_autoptr (GbkLoc) x = place (a->s[0]);
  g_autoptr (GbkLoc) y = join || x == nullptr ? nullptr : place (a->s[1]);
  if (x == nullptr || (!join && y == nullptr))
    return false;
  if (join)
    {
      g_autoptr (GbkLoc) to = gbk_loc_new_like (x, a->s[1]);
      say (gbk_loc_path (to));
      return true;
    }
  yes (gbk_loc_equal (x, y));
  yes (gbk_loc_is_under (x, y));
  yes (gbk_loc_is_child_of (x, y));
  return true;
}

static bool
say_address (const Args *a)
{
  GbkAddress out;
  if (!gbk_address_parse (a->s[0], &out))
    return false;
  say (out.host != nullptr ? out.host : "");
  say (out.base == GBK_ADDRESS_ABSOLUTE ? "root"
       : out.base == GBK_ADDRESS_HOME   ? "home"
                                        : "current");
  say (out.path);
  gbk_address_clear (&out);
  return true;
}

static bool
say_selects (const Args *a)
{
  g_autoptr (GPtrArray) all
      = gbk_selects_parse ((const char *const *) a->s + 1, (int) a->n - 1, a->s[0], nullptr);
  if (all == nullptr)
    return false;
  for (guint i = 0; i < all->len; i++)
    {
      const GbkSelect *sel = g_ptr_array_index (all, i);
      say ("|");
      say_path (sel->dir);
      say_paths (sel->names);
    }
  return true;
}

static bool
say_command (const Args *a)
{
  g_autoptr (GbkCommand) c = gbk_command_parse (a->s[1], a->s[0], nullptr);
  if (c == nullptr)
    return false;
  const char *const *files = (const char *const *) a->s + 3;
  size_t n = a->n - 3;
  bool each = gbk_command_uses (c, 'f');
  for (size_t i = 0; i < (each ? n : 1); i++)
    {
      GbkCommandArgs args = { .dir = a->s[2],
                              .files = each ? files + i : files,
                              .n_files = each ? 1 : n,
                              .run = files,
                              .n_run = n };
      g_auto (GStrv) argv = gbk_command_expand (c, &args);
      for (size_t j = 0; argv[j] != nullptr; j++)
        say (argv[j]);
      say ("|");
    }
  return true;
}

static bool
say_type (const Args *a)
{
  GbkTypeBuilder *b = gbk_type_builder_new ();
  size_t added = gbk_type_builder_load_globs2 (b, a->s[0], a->len[0]);
  gbk_type_builder_load_generic_icons (b, a->s[1], a->len[1]);
  g_autoptr (GbkTypeTable) t = gbk_type_builder_finish (b);
  GbkTypeId id = gbk_type_table_lookup (t, a->s[2], a->len[2], GBK_KIND_REGULAR, false);
  say (gbk_type_table_mime (t, id));
  say (gbk_type_table_icon (t, id));
  say (gbk_type_table_generic_icon (t, id));
  say_owned (g_strdup_printf ("%zu", added));
  return true;
}

/* Everything that a configuration says, or none if it is refused. */
static bool
say_config (const Args *a)
{
  g_autoptr (GPtrArray) errors = g_ptr_array_new_with_free_func (g_free);
  g_autoptr (GbkConfig) c = gbk_config_load_data (a->s[0], a->len[0], errors);
  if (errors->len > 0)
    return false;
  say (gbk_command_template (c->terminal));
  say (gbk_command_template (c->terminal_run));
  yes (c->show_hidden);
  yes (c->full_path_title);
  say (c->sort == GBK_SORT_NAME ? "name" : c->sort == GBK_SORT_MTIME ? "modified" : "size");
  say_owned (g_strdup_printf ("%d", c->icon_size));
  for (guint i = 0; i < c->icon_folders->len; i++)
    say_path (g_ptr_array_index (c->icon_folders, i));
  static const char *const names[] = { "a.sh", "a.PY", "a.b.c", "a.c", ".sh", "sh" };
  for (size_t i = 0; i < G_N_ELEMENTS (names); i++)
    {
      say ("|");
      const char *const *words = gbk_config_interpreter (c, names[i]);
      for (size_t j = 0; words != nullptr && words[j] != nullptr; j++)
        say (words[j]);
    }
  GbkTypeBuilder *b = gbk_type_builder_new ();
  gbk_config_apply_types (c, b);
  g_autoptr (GbkTypeTable) t = gbk_type_builder_finish (b);
  static const char *const typed[] = { "a.sh", "a.b.c", "a.C" };
  for (size_t i = 0; i < G_N_ELEMENTS (typed); i++)
    say (gbk_type_table_mime (
        t, gbk_type_table_lookup (t, typed[i], strlen (typed[i]), GBK_KIND_REGULAR, false)));
  for (guint i = 0; i < c->actions->len; i++)
    {
      const GbkAction *act = g_ptr_array_index (c->actions, i);
      say ("|");
      say (act->id);
      say (act->name);
      say (gbk_command_template (act->command));
      say (act->remote_command != nullptr ? gbk_command_template (act->remote_command) : "-");
      yes (gbk_action_matches (act, "inode/directory", true));
      yes (gbk_action_matches (act, "image/png", false));
      yes (gbk_action_matches (act, "text/plain", false));
    }
  return true;
}

/* CONFIG ON, then for each item KIND PLACE TYPE. */
static bool
say_menu (const Args *a)
{
  static const char *const names[] = {
    [GBK_MENU_SEPARATOR] = "|",
    [GBK_MENU_OPEN] = "open",
    [GBK_MENU_OPEN_TAB] = "open-tab",
    [GBK_MENU_OPEN_WINDOW] = "open-window",
    [GBK_MENU_OPEN_WITH] = "with",
    [GBK_MENU_EXECUTE] = "exec",
    [GBK_MENU_EXECUTE_TERMINAL] = "exec-term",
    [GBK_MENU_TERMINAL_HERE] = "term-here",
    [GBK_MENU_CUT] = "cut",
    [GBK_MENU_COPY] = "copy",
    [GBK_MENU_COPY_PATH] = "copy-path",
    [GBK_MENU_PASTE] = "paste",
    [GBK_MENU_PASTE_INTO] = "paste-into",
    [GBK_MENU_TRASH] = "trash",
    [GBK_MENU_DELETE] = "delete",
    [GBK_MENU_RENAME] = "rename",
    [GBK_MENU_EXECUTABLE] = "executable",
    [GBK_MENU_PROPERTIES] = "properties",
    [GBK_MENU_CREATE_FOLDER] = "create-folder",
    [GBK_MENU_CREATE_FILE] = "create-file",
    [GBK_MENU_SORT_NAME] = "sort-name",
    [GBK_MENU_SORT_MTIME] = "sort-mtime",
    [GBK_MENU_SORT_SIZE] = "sort-size",
    [GBK_MENU_SHOW_HIDDEN] = "hidden",
  };
  g_autoptr (GPtrArray) errors = g_ptr_array_new_with_free_func (g_free);
  g_autoptr (GbkConfig) c = gbk_config_load_data (a->s[0], a->len[0], errors);
  g_autoptr (GPtrArray) items = g_ptr_array_new_with_free_func ((GDestroyNotify) gbk_item_free);
  for (size_t i = 2; i + 2 < a->n; i += 3)
    {
      const char *kind = a->s[i];
      GbkLoc *loc = place (a->s[i + 1]);
      if (loc == nullptr)
        gbk_fatal ("not a place: %s", a->s[i + 1]);
      GbkItem *it = g_new0 (GbkItem, 1);
      it->loc = loc;
      it->display = g_strdup ("");
      it->mime = g_strdup (a->s[i + 2]);
      it->is_dir = kind[0] == 'd';
      it->regular = kind[0] == 'f';
      it->executable = strchr (kind, 'x') != nullptr;
      it->script = strchr (kind, 's') != nullptr;
      g_ptr_array_add (items, it);
    }
  bool bar = g_str_equal (a->s[1], "path-bar"), background = g_str_equal (a->s[1], "background");
  if (errors->len > 0 || ((bar || background) && items->len != 1))
    return false;
  g_autoptr (GArray) entries = gbk_menu_entries (c, items,
                                                 bar          ? GBK_MENU_ON_PATHBAR
                                                 : background ? GBK_MENU_ON_BACKGROUND
                                                              : GBK_MENU_ON_ITEMS);
  for (guint i = 0; i < entries->len; i++)
    {
      const GbkMenuEntry *e = &g_array_index (entries, GbkMenuEntry, i);
      say (e->kind == GBK_MENU_ACTION ? e->action->id : names[e->kind]);
    }
  return true;
}

static bool
say_clip (const Args *a, bool gnome)
{
  bool cut;
  g_autoptr (GPtrArray) paths = gbk_clip_parse (a->s[0], a->len[0], gnome, &cut);
  yes (cut);
  say_paths (paths);
  return true;
}

static bool
say_places (const Args *a)
{
  bool cut;
  g_autoptr (GPtrArray) locs = gbk_clip_parse_locs (a->s[0], a->len[0], &cut);
  yes (cut);
  for (guint i = 0; i < locs->len; i++)
    {
      const GbkLoc *loc = g_ptr_array_index (locs, i);
      say (gbk_loc_host (loc) != nullptr ? gbk_loc_host (loc) : "");
      say_path (gbk_loc_path (loc));
    }
  return true;
}

static bool
say_formats (const Args *a)
{
  g_autoptr (GPtrArray) paths = g_ptr_array_new ();
  g_autoptr (GPtrArray) locs = gbk_loc_array_new ();
  for (size_t i = 0; i < a->n; i++)
    {
      GbkLoc *loc = place (a->s[i]);
      if (loc == nullptr)
        return false;
      g_ptr_array_add (paths, a->s[i]);
      g_ptr_array_add (locs, loc);
    }
  say_owned (gbk_clip_format_gnome (paths, true));
  say_owned (gbk_clip_format_uri_list (paths));
  say_owned (gbk_clip_format_text (paths));
  say_owned (gbk_clip_format_locs (locs, false));
  return true;
}

static bool
say_pick (const Args *a)
{
  bool is_text;
  const char *target = gbk_clip_pick_target ((const char *const *) a->s, a->n, &is_text);
  if (target == nullptr)
    return false;
  say (is_text ? "text" : "media");
  say_owned (g_ascii_strdown (target, -1));
  return true;
}

static bool
say_key (const Args *a)
{
  size_t len;
  if (!g_utf8_validate_len (a->s[0], a->len[0], nullptr))
    return false;
  say_owned (gbk_sort_key_new (a->s[0], a->len[0], &len));
  return true;
}

static bool
say_order (const Args *a)
{
  size_t la, lb;
  if (!g_utf8_validate_len (a->s[0], a->len[0], nullptr)
      || !g_utf8_validate_len (a->s[1], a->len[1], nullptr))
    return false;
  g_autofree char *x = gbk_sort_key_new (a->s[0], a->len[0], &la);
  g_autofree char *y = gbk_sort_key_new (a->s[1], a->len[1], &lb);
  int order = gbk_natural_compare (x, la, y, lb);
  say (order < 0 ? "<" : order > 0 ? ">" : "=");
  return true;
}

static bool
say_url (const Args *a, bool name)
{
  g_autofree char *url = gbk_clip_url (a->s[0], a->len[0]);
  if (url == nullptr)
    return false;
  if (name)
    say_owned (gbk_clip_name_for_url (url));
  else
    say (url);
  return true;
}

static bool
answer (const char *what, const Args *a)
{
  if (g_str_equal (what, "key"))
    return say_key (a);
  if (g_str_equal (what, "compare"))
    return say_order (a);
  if (g_str_equal (what, "place"))
    return say_place (a);
  if (g_str_equal (what, "join") || g_str_equal (what, "related"))
    return say_two_places (a, g_str_equal (what, "join"));
  if (g_str_equal (what, "address"))
    return say_address (a);
  if (g_str_equal (what, "select"))
    return say_selects (a);
  if (g_str_equal (what, "command"))
    return say_command (a);
  if (g_str_equal (what, "type"))
    return say_type (a);
  if (g_str_equal (what, "config"))
    return say_config (a);
  if (g_str_equal (what, "menu"))
    return say_menu (a);
  if (g_str_equal (what, "gnome") || g_str_equal (what, "uris"))
    return say_clip (a, g_str_equal (what, "gnome"));
  if (g_str_equal (what, "places"))
    return say_places (a);
  if (g_str_equal (what, "say"))
    return say_formats (a);
  if (g_str_equal (what, "pick"))
    return say_pick (a);
  if (g_str_equal (what, "url") || g_str_equal (what, "url-name"))
    return say_url (a, g_str_equal (what, "url-name"));
  if (g_str_equal (what, "extension"))
    say (gbk_clip_ext_for_type (a->s[0]));
  else
    gbk_fatal ("unknown question: %s", what);
  return true;
}

static char *
from_hex (const char *hex, size_t *len)
{
  *len = strlen (hex) / 2;
  char *out = g_malloc0 (*len + 1);
  for (size_t i = 0; i < *len; i++)
    out[i]
        = (char) (g_ascii_xdigit_value (hex[2 * i]) * 16 + g_ascii_xdigit_value (hex[2 * i + 1]));
  return out;
}

int
main (void)
{
  g_setenv ("HOME", "/home/me", true);   /* for "~" in a configuration */
  char *line = nullptr;
  size_t size = 0;
  ssize_t n;
  while ((n = getline (&line, &size, stdin)) > 0)
    {
      /* Not g_strchomp: a last word that is empty ends the line with a space. */
      if (line[n - 1] == '\n')
        line[n - 1] = '\0';
      g_auto (GStrv) words = g_strsplit (line, " ", 64);
      static char nothing[1];
      Args a = { 0 };
      for (size_t i = 0; i < G_N_ELEMENTS (a.s); i++)
        a.s[i] = nothing;
      for (size_t i = 1; words[i] != nullptr; i++, a.n++)
        a.s[a.n] = from_hex (words[i], &a.len[a.n]);
      if (!answer (words[0], &a))
        fputs (" none", stdout);
      putchar ('\n');
      for (size_t i = 0; i < a.n; i++)
        g_free (a.s[i]);
    }
  free (line);
  return 0;
}
