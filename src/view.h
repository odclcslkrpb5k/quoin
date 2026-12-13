/* Compact view: icon + name items flowing top-to-bottom in columns, columns left-to-right,
 * scrolling horizontally. (Thunar's "Compact view" at the smallest zoom; the only view.)
 *
 * Holds model handles only, never entry pointers, across main-loop iterations. Selection
 * and cursor survive re-sorts and live updates; handles that stop resolving drop out. */
#pragma once

#include "dirmodel.h"
#include "config.h"
#include "dnd.h"
#include "git.h"

GBK_ASSUME_NONNULL_BEGIN

#define GBK_TYPE_VIEW (gbk_view_get_type ())
G_DECLARE_FINAL_TYPE (GbkView, gbk_view, GBK, VIEW, GtkWidget)

/* Signals:
 *   "activate"          (no args) user double-clicked or pressed Enter: act on selection
 *   "selection-changed" (no args)
 *   "context-menu"      (GdkEvent *trigger, may be nullptr for keyboard) right-click or
 *                       Menu key. Selection already reflects the target: empty selection
 *                       means the current directory itself.
 *   "drop"              (GPtrArray *locs, guint64 folder, GdkEvent *trigger) local files
 *                       were dropped; `folder` is the GbkHandle of the folder item they
 *                       were dropped on, or GBK_HANDLE_NONE for the view's own folder.
 *                       Nothing has been done with them: the handler decides (asks). */

GBK_UI GtkWidget *gbk_view_new (GbkTypeTable *types);

/* Takes a reference. nullptr clears. Resets cursor and selection. */
GBK_UI void gbk_view_set_model (GbkView *v, GbkDirModel *_Nullable model);
GbkDirModel *gbk_view_get_model (const GbkView *v);

GbkHandle gbk_view_cursor (const GbkView *v);
/* Moves the cursor to `h` (if visible), selects only it, scrolls it into view. */
GBK_UI void gbk_view_select_only (GbkView *v, GbkHandle h);
GBK_UI void gbk_view_select_all (GbkView *v);
/* Select exactly the visible ones of `handles`; the cursor goes to the first in view order. */
GBK_UI void gbk_view_set_selection (GbkView *v, const GbkHandle *handles, size_t n);
GBK_UI void gbk_view_unselect_all (GbkView *v);
size_t gbk_view_n_selected (GbkView *v);
/* Selected handles in visible order. g_free the result. */
GbkHandle *gbk_view_selected (GbkView *v, size_t *n);
bool gbk_view_is_selected (GbkView *v, GbkHandle h);
/* Names in this folder that are open for editing (from another machine, edits.h): drawn
 * with an emblem and a bold name. A set of char* (referenced); nullptr: none. */
GBK_UI void gbk_view_set_marked (GbkView *v, GHashTable *_Nullable names);
bool gbk_view_is_marked (const GbkView *v, GbkHandle h);
/* Git states of names in this folder (git.h: raw name -> state, referenced; nullptr: none),
 * and of names not in it: drawn on a coloured background, bold, or italic when ignored. */
GBK_UI void gbk_view_set_git (GbkView *v, GHashTable *_Nullable names, GbkGitState inherit);
GbkGitState gbk_view_git_state (const GbkView *v, GbkHandle h);

/* How items are shown: Compact (small icons, names beside them, columns scrolling
 * sideways) or Icons (big icons, names below in two lines at most, rows scrolling down).
 * `icon_size` (px, clamped to GBK_VIEW_ICON_MIN..MAX) is the Icons view's. The scrolled
 * window around the view must scroll the matching way (browser.c). */
typedef enum
{
  GBK_VIEW_COMPACT,
  GBK_VIEW_ICONS,
} GbkViewMode;
#define GBK_VIEW_ICON_MIN GBK_ICON_SIZE_MIN
#define GBK_VIEW_ICON_MAX GBK_ICON_SIZE_MAX
GBK_UI void gbk_view_set_mode (GbkView *v, GbkViewMode mode, int icon_size);
GbkViewMode gbk_view_mode (const GbkView *v);
/* Tests: the label the Icons view shows for `h` (an AppImage's name and version once
 * known), and whether it has the AppImage's own icon yet. */
GBK_UI const char *gbk_view_label_for_test (GbkView *v, GbkHandle h);
GBK_UI bool gbk_view_has_app_icon_for_test (GbkView *v, GbkHandle h);

/* Keyboard-style cursor movement, used by the key handler and by tests. */
typedef enum
{
  GBK_MOVE_ITEM,       /* count = +-1: down/up within the flow */
  GBK_MOVE_COLUMN,     /* count = +-1: one line across the flow: the next column (Compact),
                    * the next row (Icons) */
  GBK_MOVE_PAGE,       /* count = +-1: one screenful of columns */
  GBK_MOVE_ENDS,       /* count < 0: first item; > 0: last item */
} GbkMoveStep;

typedef enum
{
  GBK_SELECT_REPLACE,  /* plain: select just the new cursor item */
  GBK_SELECT_EXTEND,   /* Shift: select the range from the anchor */
  GBK_SELECT_NONE,     /* Ctrl: move the cursor only */
} GbkSelectMode;

GBK_UI void gbk_view_move_cursor (GbkView *v, GbkMoveStep step, int count, GbkSelectMode mode);
GBK_UI void gbk_view_toggle_cursor (GbkView *v);            /* Space */

/* Type-ahead: append text to the search buffer and jump to the first visible item whose
 * name starts with the buffer (case-insensitive). Returns false if nothing matches. */
GBK_UI bool gbk_view_type_ahead (GbkView *v, const char *utf8);
const char *gbk_view_type_ahead_text (GbkView *v);   /* "" when idle */

/* Layout introspection for tests. */
size_t gbk_view_rows_per_column (const GbkView *v);
GBK_UI GbkHandle gbk_view_item_at (GbkView *v, double x, double y);   /* widget coordinates */

/* Drag and drop (see dnd.h). Tests: what a drag of the current selection would carry. */
[[nodiscard]] GbkDragOut *gbk_view_drag_out_for_test (GbkView *v);
/* Would a drop at (x, y) be accepted, and where (*folder: an item, or NONE for the view's
 * folder)? `from_self`: the drag started in this view. */
GBK_UI bool gbk_view_drop_target_at (GbkView *v, double x, double y, bool from_self,
                                     GbkHandle *folder);
/* Tests: as if `uri_list` were dropped at (x, y) from another app. */
GBK_UI bool gbk_view_drop_for_test (GbkView *v, const char *uri_list, double x, double y,
                                    GdkEvent *trigger);
/* Tests: as if `locs` (GbkLoc*) were dropped at (x, y) from a Quoin window. */
GBK_UI bool gbk_view_drop_locs_for_test (GbkView *v, GPtrArray *locs, double x, double y,
                                         GdkEvent *trigger);

GBK_ASSUME_NONNULL_END
