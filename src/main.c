#include "edits.h"
#include "selects.h"
#include "notify.h"
#include "lifetime.h"
#include "window.h"

typedef struct
{
  GbkContext *ctx;
  GbkLoc *start;
  GbkAddress remote;     /* host:folder on the command line (host nullptr: none) */
  GPtrArray *selects;    /* GbkSelect: --select's, by folder, in order; nullptr: none */
} App;

/* Also the icon's name (data/icons), as Galley's is. */
#define APP_ID "io.github.odclcslkrpb5k.Quoin"

GBK_UI static void
on_activate (GtkApplication *gtk_app, App *app)
{
  gtk_window_set_default_icon_name (APP_ID);
  gbk_window_install_accels (gtk_app);
  gbk_edits_init (gtk_app, app->ctx);   /* saves back to other machines; unsent ones offered */

  if (app->selects != nullptr)
    for (guint i = 0; i < app->selects->len; i++)
      {
        const GbkSelect *sel = g_ptr_array_index (app->selects, i);
        g_autoptr (GbkLoc) dir = gbk_loc_new_local (sel->dir);
        GbkWindow *sw = gbk_window_new (gtk_app, app->ctx, dir);
        gtk_widget_show_all (GTK_WIDGET (sw));
        gbk_window_select_names (sw, sel->names);
      }
  GbkWindow *w = app->selects != nullptr ? nullptr : gbk_window_new (gtk_app, app->ctx, app->start);
  if (w != nullptr)
    gtk_widget_show_all (GTK_WIDGET (w));
  if (w != nullptr && app->remote.host != nullptr)
    gbk_window_open_address (w, &app->remote);   /* says "Connecting…" until it can go */

  for (guint i = 0; i < app->ctx->config_errors->len; i++)
    g_printerr ("quoin: config: %s\n",
                (const char *) g_ptr_array_index (app->ctx->config_errors, i));
}

int
main (int argc, char **argv)
{
  gbk_ui_enter ();   /* this thread is the UI thread (prelude.h) */
  if (argc == 2 && g_str_equal (argv[1], "--version"))
    {
      printf ("quoin %s\n", GBK_VERSION);
      return 0;
    }
  bool select = argc >= 2 && g_str_equal (argv[1], "--select");
  if ((select && argc < 3) || (!select && argc > 2) || (!select && argc == 2 && argv[1][0] == '-'))
    {
      fprintf (stderr, "usage: quoin [FOLDER | HOST:FOLDER]\n"
                       "       quoin --select PATH...   (each in a window on its folder)\n"
                       "       quoin --version\n");
      return 2;
    }
  /* Relative paths resolve against where we were started; default: the current dir. */
  g_autofree char *cwd = g_get_current_dir ();
  g_autoptr (GPtrArray) selects = nullptr;
  if (select)
    {
      g_autoptr (GError) error = nullptr;
      selects = gbk_selects_parse ((const char *const *) argv + 2, argc - 2, cwd, &error);
      if (selects == nullptr)
        {
          fprintf (stderr, "quoin: %s\n", error->message);
          return 2;
        }
      argc = 1;   /* the rest is the usual start, in the current dir */
    }

  App app = { .ctx = gbk_context_new (nullptr), .selects = selects };
  /* host:folder (scp's rule) opens there; the window starts here meanwhile. */
  GbkAddress a = { 0 };
  if (argc == 2 && gbk_address_parse (argv[1], &a) && a.host != nullptr)
    app.remote = a;
  else
    gbk_address_clear (&a);
  g_autofree char *start
      = g_canonicalize_filename (argc == 2 && app.remote.host == nullptr ? argv[1] : cwd, cwd);
  app.start = gbk_loc_new_local (start);

  /* NON_UNIQUE: each invocation is its own process, so a crash can't take other windows
   * with it. We parse argv ourselves; GApplication gets none of it. */
  GtkApplication *gtk_app = gtk_application_new (APP_ID, G_APPLICATION_NON_UNIQUE);
  gbk_connect (G_OBJECT (gtk_app), gtk_app, "activate", G_CALLBACK (on_activate), &app);
  char *no_args[] = { argv[0], nullptr };
  int status = g_application_run (G_APPLICATION (gtk_app), 1, no_args);
  gbk_edits_shutdown ();
  gbk_notify_shutdown ();
  g_object_unref (gtk_app);
  gbk_context_unref (app.ctx);
  gbk_loc_unref (app.start);
  gbk_address_clear (&app.remote);

  /* Everything has been torn down; any registration still alive is a lifetime bug.
   * (Scanner workers are detached and may still be finishing; they hold no callbacks.)
   * Said, not fatal: at this point nothing can go wrong for the person any more, and a
   * core dump on the way out reads as a crash (user, 2026-10-18). Tests check the same
   * thing themselves, fatally; under G_DEBUG=fatal-criticals this aborts too. */
  if (gbk_lifetime_live () != 0)
    g_critical ("%d signal connection(s)/source(s) outlived their owners (a bug: please report "
                "it)",
                gbk_lifetime_live ());
  return status;
}
