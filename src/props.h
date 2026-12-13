/* Properties window for one file or folder: name, location, type, size, link target,
 * dates (modified / accessed / changed / created), owner and group, and the read / write /
 * execute permissions for owner, group and others, changed with Apply.
 *
 * Details are read on a worker (an info job), so a hung network mount can't freeze it.
 * Not modal; closes with its parent window, Escape or Close. */
#pragma once
#include "loc.h"

GBK_ASSUME_NONNULL_BEGIN

#define GBK_TYPE_PROPS (gbk_props_get_type ())
G_DECLARE_FINAL_TYPE (GbkProps, gbk_props, GBK, PROPS, GtkWindow)

/* `mime` is the type from the extension table (shown for files). */
GBK_UI GbkProps *gbk_props_new (GtkWindow *parent, GbkLoc *loc, const char *mime);

/* For tests. */
bool gbk_props_loaded (const GbkProps *p);                          /* details are on screen */
GBK_UI const char *_Nullable gbk_props_value (
    GbkProps *p, const char *field); /* "Modified" etc.; nullptr if absent */
/* who: 0 owner, 1 group, 2 others; what: 0 read, 1 write, 2 execute. */
GtkToggleButton *gbk_props_permission (GbkProps *p, int who, int what);
GBK_UI GtkButton *gbk_props_apply_button (GbkProps *p);
GBK_UI const char *gbk_props_octal (GbkProps *p);

GBK_ASSUME_NONNULL_END
