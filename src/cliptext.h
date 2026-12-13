/* File clipboard formats, shared with other file managers and apps.
 *   x-special/gnome-copied-files: "copy" or "cut", then one file:// URI per line
 *   text/uri-list:                URIs separated by CRLF; '#' lines are comments
 *   text/plain:                   paths, one per line (for pasting into terminals/editors)
 * Parsing handles input from any application: it's fuzzed. */
#pragma once
#include "loc.h"

GBK_ASSUME_NONNULL_BEGIN

/* Build the clipboard payloads for absolute `paths`. Free with g_free. */
[[nodiscard]] char *gbk_clip_format_gnome (GPtrArray *paths, bool cut);
[[nodiscard]] char *gbk_clip_format_uri_list (GPtrArray *paths);
[[nodiscard]] char *gbk_clip_format_text (GPtrArray *paths);

/* Parse clipboard data (need not be NUL-terminated). Returns absolute local paths (char*,
 * owned); non-file URIs and garbage lines are skipped. `gnome`: data is in the
 * gnome-copied-files format; *cut tells whether it was a cut. Never nullptr. */
[[nodiscard]] GPtrArray *gbk_clip_parse (const char *data, size_t len, bool gnome, bool *cut);

/* Between Quoin windows only (x-special/quoin-locations): locations on any machine.
 * "copy" or "cut", then a line per location: host (empty: this machine), a tab, the path,
 * both %-escaped. Other applications never see this target: they get files only for what
 * is on this machine. Parsing skips bad lines and refuses invalid hosts. Never nullptr. */
[[nodiscard]] char *gbk_clip_format_locs (const GPtrArray *locs, bool cut);
[[nodiscard]] GPtrArray *gbk_clip_parse_locs (const char *data, size_t len, bool *cut);

/* ---- what isn't files: saved as a new file when pasted (window.c) ---- */

/* Of the clipboard's `targets` (MIME types and X names), the one to save, or nullptr:
 * a picture first (image/png, then other image formats), then other media (audio, video,
 * application/pdf), then text. *is_text: it is text (read it as text, which
 * converts it to UTF-8). */
[[nodiscard]] const char *_Nullable gbk_clip_pick_target (const char *const *targets, size_t n,
                                                          bool *is_text);

/* `text` as a single http:// or https:// URL (spaces around it ignored), or nullptr.
 * g_free. */
[[nodiscard]] char *_Nullable gbk_clip_url (const char *text, size_t len);

/* A file name for what `url` fetches: the last part of its path, %-decoded, if that makes
 * a sensible file name; else "download". g_free. */
[[nodiscard]] char *gbk_clip_name_for_url (const char *url);

/* The usual extension for a MIME type (".png"); "" if none is known. */
const char *gbk_clip_ext_for_type (const char *type);

GBK_ASSUME_NONNULL_END
