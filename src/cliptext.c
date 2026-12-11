#include "cliptext.h"

#define MAX_CLIP_BYTES (16u << 20)

static char *
join_uris (GPtrArray *paths, const char *sep, const char *prefix, bool trailing)
{
  GString *s = g_string_new (prefix);
  for (guint i = 0; i < paths->len; i++)
    {
      g_autofree char *uri = g_filename_to_uri (g_ptr_array_index (paths, i), nullptr, nullptr);
      if (uri == nullptr)
        continue;                     /* not absolute: can't express it */
      if (i > 0 || prefix[0] != '\0')
        if (s->len > 0)
          g_string_append (s, sep);
      g_string_append (s, uri);
    }
  if (trailing && s->len > 0)
    g_string_append (s, sep);
  return g_string_free (s, false);
}

char *
gbk_clip_format_gnome (GPtrArray *paths, bool cut)
{
  return join_uris (paths, "\n", cut ? "cut" : "copy", false);
}

char *
gbk_clip_format_uri_list (GPtrArray *paths)
{
  return join_uris (paths, "\r\n", "", true);
}

char *
gbk_clip_format_text (GPtrArray *paths)
{
  GString *s = g_string_new ("");
  for (guint i = 0; i < paths->len; i++)
    {
      g_autofree char *shown = g_filename_display_name (g_ptr_array_index (paths, i));
      if (i > 0)
        g_string_append_c (s, '\n');
      g_string_append (s, shown);
    }
  return g_string_free (s, false);
}

GPtrArray *
gbk_clip_parse (const char *data, size_t len, bool gnome, bool *cut)
{
  GPtrArray *out = g_ptr_array_new_with_free_func (g_free);
  *cut = false;
  if (data == nullptr || len > MAX_CLIP_BYTES)
    return out;
  g_autofree char *text = g_strndup (data, len);   /* stops at an embedded NUL */
  g_auto (GStrv) lines = g_strsplit (text, "\n", -1);

  for (size_t i = 0; lines[i] != nullptr; i++)
    {
      char *line = g_strstrip (lines[i]);           /* also drops the \r of CRLF */
      if (line[0] == '\0' || line[0] == '#')
        continue;
      if (gnome && i == 0)
        {
          *cut = g_str_equal (line, "cut");
          if (g_str_equal (line, "cut") || g_str_equal (line, "copy"))
            continue;
        }
      /* Ask for the hostname: otherwise GLib silently drops it, and file://otherhost/x
       * would become our local /x. Only local URIs are files we can act on. */
      g_autofree char *host = nullptr;
      g_autofree char *path = g_filename_from_uri (line, &host, nullptr);
      if (path == nullptr || !g_path_is_absolute (path))
        continue;
      if (host != nullptr && host[0] != '\0' && !g_str_equal (host, "localhost"))
        continue;
      g_ptr_array_add (out, g_steal_pointer (&path));
    }
  return out;
}

/* ---- locations, between Quoin windows ---- */

static char *
escape (const char *s)
{
  return g_uri_escape_string (s, "/", false);
}

char *
gbk_clip_format_locs (const GPtrArray *locs, bool cut)
{
  GString *s = g_string_new (cut ? "cut" : "copy");
  for (guint i = 0; i < locs->len; i++)
    {
      const GbkLoc *loc = g_ptr_array_index (locs, i);
      const char *host = gbk_loc_host (loc);
      g_autofree char *h = escape (host != nullptr ? host : "");
      g_autofree char *p = escape (gbk_loc_path (loc));
      g_string_append_printf (s, "\n%s\t%s", h, p);
    }
  return g_string_free (s, false);
}

GPtrArray *
gbk_clip_parse_locs (const char *data, size_t len, bool *cut)
{
  GPtrArray *out = gbk_loc_array_new ();
  *cut = false;
  if (data == nullptr || len > MAX_CLIP_BYTES)
    return out;
  g_autofree char *text = g_strndup (data, len);   /* stops at an embedded NUL */
  g_auto (GStrv) lines = g_strsplit (text, "\n", -1);
  if (lines[0] == nullptr || (!g_str_equal (lines[0], "copy") && !g_str_equal (lines[0], "cut")))
    return out;
  *cut = g_str_equal (lines[0], "cut");
  for (size_t i = 1; lines[i] != nullptr; i++)
    {
      const char *tab = strchr (lines[i], '\t');
      if (tab == nullptr)
        continue;
      g_autofree char *h_esc = g_strndup (lines[i], (size_t) (tab - lines[i]));
      /* Unescaping refuses %00: no NUL can hide in a host or a path. */
      g_autofree char *host = g_uri_unescape_string (h_esc, nullptr);
      g_autofree char *path = g_uri_unescape_string (tab + 1, nullptr);
      if (host == nullptr || path == nullptr || path[0] != '/')
        continue;
      GbkLoc *loc = host[0] == '\0' ? gbk_loc_new_local (path) : gbk_loc_new_remote (host, path);
      if (loc != nullptr)
        g_ptr_array_add (out, loc);
    }
  return out;
}

/* ---- what isn't files ---- */

static const char *const IMAGES[] = { "image/png",     "image/jpeg", "image/webp", "image/gif",
                                      "image/svg+xml", "image/avif", "image/bmp",  "image/tiff" };
static const char *const TEXTS[]
    = { "UTF8_STRING", "text/plain;charset=utf-8", "text/plain", "STRING", "TEXT" };

static bool
has_target (const char *const *targets, size_t n, const char *want)
{
  for (size_t i = 0; i < n; i++)
    if (targets[i] != nullptr && g_ascii_strcasecmp (targets[i], want) == 0)
      return true;
  return false;
}

/* The first of `targets` starting with `prefix` (or equal to `exact`). */
static const char *
first_with (const char *const *targets, size_t n, const char *prefix, const char *exact)
{
  for (size_t i = 0; i < n; i++)
    if (targets[i] != nullptr
        && ((prefix != nullptr && g_ascii_strncasecmp (targets[i], prefix, strlen (prefix)) == 0
             && targets[i][strlen (prefix)] != '\0')
            || (exact != nullptr && g_ascii_strcasecmp (targets[i], exact) == 0)))
      return targets[i];
  return nullptr;
}

const char *
gbk_clip_pick_target (const char *const *targets, size_t n, bool *is_text)
{
  *is_text = false;
  for (size_t i = 0; i < G_N_ELEMENTS (IMAGES); i++)
    if (has_target (targets, n, IMAGES[i]))
      return IMAGES[i];
  const char *other = first_with (targets, n, "image/", nullptr);
  if (other == nullptr)
    other = first_with (targets, n, "audio/", nullptr);
  if (other == nullptr)
    other = first_with (targets, n, "video/", nullptr);
  if (other == nullptr)
    other = first_with (targets, n, nullptr, "application/pdf");
  if (other != nullptr)
    return other;
  for (size_t i = 0; i < G_N_ELEMENTS (TEXTS); i++)
    if (has_target (targets, n, TEXTS[i]))
      {
        *is_text = true;
        return TEXTS[i];
      }
  return nullptr;
}

char *
gbk_clip_url (const char *text, size_t len)
{
  if (len > 8192 || memchr (text, '\0', len) != nullptr)
    return nullptr;
  g_autofree char *s = g_strndup (text, len);
  g_strstrip (s);
  for (const char *c = s; *c != '\0'; c++)
    if ((unsigned char) *c <= ' ' || (unsigned char) *c == 0x7f)
      return nullptr;               /* one URL: no spaces, lines or controls inside */
  if (!g_utf8_validate (s, -1, nullptr))
    return nullptr;
  g_autoptr (GUri) uri = g_uri_parse (s, G_URI_FLAGS_ENCODED, nullptr);
  if (uri == nullptr)
    return nullptr;
  const char *scheme = g_uri_get_scheme (uri);
  const char *host = g_uri_get_host (uri);
  if ((g_ascii_strcasecmp (scheme, "http") != 0 && g_ascii_strcasecmp (scheme, "https") != 0)
      || host == nullptr || host[0] == '\0')
    return nullptr;
  return g_steal_pointer (&s);
}

char *
gbk_clip_name_for_url (const char *url)
{
  g_autoptr (GUri) uri = g_uri_parse (url, G_URI_FLAGS_ENCODED, nullptr);
  const char *path = uri != nullptr ? g_uri_get_path (uri) : nullptr;
  if (path == nullptr)
    return g_strdup ("download");
  g_autofree char *trimmed = g_strdup (path);
  size_t len = strlen (trimmed);
  while (len > 0 && trimmed[len - 1] == '/')
    trimmed[--len] = '\0';
  const char *slash = strrchr (trimmed, '/');
  const char *last = slash != nullptr ? slash + 1 : trimmed;
  /* nullptr if it hides a '/' or a NUL. */
  g_autofree char *name = g_uri_unescape_string (last, "/");
  if (name == nullptr || name[0] == '\0' || strcmp (name, ".") == 0 || strcmp (name, "..") == 0
      || strlen (name) > 200 || !g_utf8_validate (name, -1, nullptr))
    return g_strdup ("download");
  for (const char *c = name; *c != '\0'; c++)
    if ((unsigned char) *c < ' ' || (unsigned char) *c == 0x7f)
      return g_strdup ("download");
  return g_steal_pointer (&name);
}

const char *
gbk_clip_ext_for_type (const char *type)
{
  static const char *const map[][2] = {
    { "image/png", ".png" },       { "image/jpeg", ".jpg" },    { "image/webp", ".webp" },
    { "image/gif", ".gif" },       { "image/svg+xml", ".svg" }, { "image/avif", ".avif" },
    { "image/bmp", ".bmp" },       { "image/tiff", ".tiff" },   { "image/x-icon", ".ico" },
    { "application/pdf", ".pdf" }, { "audio/mpeg", ".mp3" },    { "audio/ogg", ".ogg" },
    { "audio/wav", ".wav" },       { "audio/x-wav", ".wav" },   { "audio/flac", ".flac" },
    { "video/mp4", ".mp4" },       { "video/webm", ".webm" },   { "text/plain", ".txt" },
  };
  for (size_t i = 0; i < G_N_ELEMENTS (map); i++)
    if (g_ascii_strcasecmp (type, map[i][0]) == 0)
      return map[i][1];
  return "";
}
