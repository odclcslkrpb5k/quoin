/* For the tests: another application owning the CLIPBOARD, as a screenshot tool does: a
 * picture (image/png) of the given number of bytes, until killed. Says "ready" on stdout
 * once it owns it. */

static guchar *picture;
static size_t picture_len;

static void
get (GtkClipboard *cb G_GNUC_UNUSED, GtkSelectionData *sd, guint info G_GNUC_UNUSED,
     void *data G_GNUC_UNUSED)
{
  gtk_selection_data_set (sd, gtk_selection_data_get_target (sd), 8, picture, (int) picture_len);
}

static void
lost (GtkClipboard *cb G_GNUC_UNUSED, void *data G_GNUC_UNUSED)
{
}

int
main (int argc, char **argv)
{
  gtk_init (&argc, &argv);
  guint64 n = 0;
  if (argc != 2 || !g_ascii_string_to_unsigned (argv[1], 10, 1, G_MAXINT, &n, nullptr))
    gbk_fatal ("usage: clip-owner BYTES");
  picture_len = (size_t) n;
  picture = g_malloc (picture_len);
  for (size_t i = 0; i < picture_len; i++)
    picture[i] = (guchar) (i * 7);
  g_autofree char *target = g_strdup ("image/png");
  GtkTargetEntry t = { target, 0, 0 };
  if (!gtk_clipboard_set_with_data (gtk_clipboard_get (GDK_SELECTION_CLIPBOARD), &t, 1, get, lost,
                                    nullptr))
    gbk_fatal ("the clipboard couldn't be taken");
  printf ("ready\n");
  fflush (stdout);
  for (;;)
    g_main_context_iteration (nullptr, true);
}
