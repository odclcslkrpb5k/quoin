/* quoin --select PATH...: open each path's folder with it selected, as file managers do
 * for "Show in folder" (org.freedesktop.FileManager1's ShowItems). */
#pragma once

GBK_ASSUME_NONNULL_BEGIN

typedef struct
{
  char *dir;             /* absolute */
  GPtrArray *names;      /* char*, to select in it, in the order given */
} GbkSelect;

void gbk_select_free (GbkSelect *sel);

/* `n` arguments (paths, relative to `cwd` or absolute, or file:// URIs), grouped by folder
 * in the order first seen: one window each. Repeats are dropped; "/" opens "/" with
 * nothing selected. A GPtrArray of GbkSelect, or nullptr and `error` (an argument that
 * isn't a local file). */
[[nodiscard]] GPtrArray *_Nullable gbk_selects_parse (const char *const *args, int n,
                                                      const char *cwd, GError **error);

GBK_ASSUME_NONNULL_END
