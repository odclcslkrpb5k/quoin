/* File operations from the command line, for tests/programs/fileops.py. The Rust version of
 * this program takes the same arguments and prints the same lines, so the same tests judge
 * both. Never installed.
 *
 *   fileops-driver [--other-disk] [--flush-fails] [--step] COMMAND ARGUMENT...
 *     copy|move DEST SOURCE...     trash|delete SOURCE...
 *     upload TARGET EDITED [BASE]  BASE: as TOKEN below; without it, the target as it is now
 *     rename PATH NAME             create file|folder DIR NAME
 *     executable on|off PATH...    permissions OCTAL PATH
 *     info PATH                    free-name DIR NAME      numbered-name NAME N
 *     errors                       each errno, with the kind of error it is
 *
 * --other-disk: moves act as if the destination were on another disk. --flush-fails: making
 * a copy durable fails (EIO). --step: also ask at every progress report.
 *
 * Lines out: a word, then fields, separated by tabs, each escaped as in C. A line that ends
 * in "?" waits for an answer, one line: the test may change files before it answers.
 *   conflict? SOURCE DEST file|folder       replace|skip|both|cancel, or "all " and one
 *   error? PATH CODE MESSAGE                skip|cancel
 *   untrashable? PATH                       delete|keep
 *   progress? DONE TOTAL PATH               go|cancel
 *   upload? TARGET changed|linked           replace|skip|both|cancel
 *   created NAME      value NAME VALUE      token TOKEN      flushes N
 *   ok, or failed CODE MESSAGE              always the last line
 * CODE is GLib's name for the error (G_IO_ERROR_...'s nick), or "other". Exit status 0 when
 * the last line was printed, whatever it says; 2: bad arguments or answers. */
#include "fileops.h"

typedef struct
{
  bool step;
  bool cancelled;
} Driver;

static void
line (const char *word, ...)
{
  g_autoptr (GString) s = g_string_new (word);
  va_list ap;
  va_start (ap, word);
  for (const char *f = va_arg (ap, const char *); f != nullptr; f = va_arg (ap, const char *))
    {
      g_autofree char *escaped = g_strescape (f, nullptr);
      g_string_append_printf (s, "\t%s", escaped);
    }
  va_end (ap);
  if (puts (s->str) < 0 || fflush (stdout) != 0)
    exit (2);
}

static void
bad (const char *what)
{
  fprintf (stderr, "fileops-driver: bad %s\n", what);
  exit (2);
}

static char *
answer (void)
{
  char buf[64];
  if (fgets (buf, sizeof buf, stdin) == nullptr)
    bad ("answer: none came");
  return g_strdup (g_strchomp (buf));
}

static GbkChoice
choice (const char *word)
{
  static const char *const words[] = { "replace", "skip", "both", "cancel" };
  static const GbkChoice choices[]
      = { GBK_CHOICE_REPLACE, GBK_CHOICE_SKIP, GBK_CHOICE_KEEP_BOTH, GBK_CHOICE_CANCEL };
  for (size_t i = 0; i < G_N_ELEMENTS (words); i++)
    if (g_str_equal (word, words[i]))
      return choices[i];
  bad ("answer");
  return GBK_CHOICE_CANCEL;
}

static const char *
code (const GError *error)
{
  if (error->domain != G_IO_ERROR)
    return "other";
  g_autoptr (GEnumClass) c = g_type_class_ref (G_TYPE_IO_ERROR_ENUM);
  const GEnumValue *v = g_enum_get_value (c, error->code);
  return v != nullptr ? v->value_nick : "other";
}

static GbkChoice
on_conflict (const char *src, const char *dst, bool dst_is_dir, bool *apply_all, void *)
{
  line ("conflict?", src, dst, dst_is_dir ? "folder" : "file", (char *) nullptr);
  g_autofree char *a = answer ();
  *apply_all = g_str_has_prefix (a, "all ");
  return choice (*apply_all ? a + 4 : a);
}

static GbkChoice
on_error (const char *path, const GError *error, void *)
{
  line ("error?", path, code (error), error->message, (char *) nullptr);
  g_autofree char *a = answer ();
  return choice (a);
}

static bool
on_untrashable (const char *path, void *)
{
  line ("untrashable?", path, (char *) nullptr);
  g_autofree char *a = answer ();
  if (!g_str_equal (a, "delete") && !g_str_equal (a, "keep"))
    bad ("answer");
  return g_str_equal (a, "delete");
}

static void
on_progress (uint64_t done, uint64_t total, const char *current, void *data)
{
  Driver *d = data;
  if (!d->step || d->cancelled)
    return;
  g_autofree char *n = g_strdup_printf ("%" PRIu64, done);
  g_autofree char *of = g_strdup_printf ("%" PRIu64, total);
  line ("progress?", n, of, current != nullptr ? current : "", (char *) nullptr);
  g_autofree char *a = answer ();
  if (g_str_equal (a, "cancel"))
    d->cancelled = true;
  else if (!g_str_equal (a, "go"))
    bad ("answer");
}

static bool
is_cancelled (void *data)
{
  return ((const Driver *) data)->cancelled;
}

static GbkChoice
on_upload (const char *target, bool linked, void *)
{
  line ("upload?", target, linked ? "linked" : "changed", (char *) nullptr);
  g_autofree char *a = answer ();
  return choice (a);
}

static void
value (const char *name, const char *v)
{
  line ("value", name, v, (char *) nullptr);
}

static void
number (const char *name, int64_t n)
{
  g_autofree char *s = g_strdup_printf ("%" PRId64, n);
  value (name, s);
}

static void
put_token (const GbkFileToken *t)
{
  g_autofree char *s
      = g_strdup_printf ("%" PRIu64 ":%" PRIu64 ":%" PRIu64 ":%" PRIu64 ":%" PRId64 ":%" PRId64,
                         t->dev, t->ino, t->size, t->nlink, t->mtime_ns, t->ctime_ns);
  line ("token", s, (char *) nullptr);
}

static GbkFileToken
get_token (const char *target, const char *text)
{
  GbkFileToken t = { 0 };
  if (text == nullptr)
    {
      struct stat st;
      if (lstat (target, &st) != 0)
        bad ("target");
      return gbk_file_token_of (&st);
    }
  g_auto (GStrv) p = g_strsplit (text, ":", -1);
  uint64_t v[6];
  if (g_strv_length (p) != G_N_ELEMENTS (v))
    bad ("token");
  for (size_t i = 0; i < G_N_ELEMENTS (v); i++)
    if (!g_ascii_string_to_unsigned (p[i], 10, 0, INT64_MAX, &v[i], nullptr))
      bad ("token");
  t = (GbkFileToken) { .dev = v[0],
                       .ino = v[1],
                       .size = v[2],
                       .nlink = v[3],
                       .mtime_ns = (int64_t) v[4],
                       .ctime_ns = (int64_t) v[5] };
  return t;
}

[[nodiscard]] static bool
upload (char **args, int n, const GbkOpsHooks *hooks, GError **error)
{
  if (n != 2 && n != 3)
    bad ("arguments");
  GbkFileToken base = get_token (args[0], n == 3 ? args[2] : nullptr), now;
  g_autoptr (GbkSource) here = gbk_source_local ();
  g_autofree char *written = nullptr;
  if (!gbk_ops_upload (here, args[1], args[0], &base, hooks, &written, &now, error))
    return false;
  if (written != nullptr)
    {
      line ("created", written, (char *) nullptr);
      put_token (&now);
    }
  return true;
}

[[nodiscard]] static bool
info (const char *path, GError **error)
{
  g_autoptr (GbkFileInfo) i = gbk_ops_info (path, error);
  if (i == nullptr)
    return false;
  g_autofree char *mode = g_strdup_printf ("%o", i->mode);
  value ("mode", mode);
  value ("link", i->symlink ? (i->dangling ? "dangling" : "yes") : "no");
  if (i->link_target != nullptr)
    value ("target", i->link_target);
  number ("size", (int64_t) i->size);
  number ("uid", i->uid);
  number ("gid", i->gid);
  number ("atime", i->atime_ns);
  number ("mtime", i->mtime_ns);
  number ("ctime", i->ctime_ns);
  return true;
}

[[nodiscard]] static bool
run (const char *cmd, char **args, int n, const GbkOpsHooks *hooks, GError **error)
{
  static const struct
  {
    const char *name;
    GbkOpKind kind;
    bool dest;
  } jobs[] = { { "copy", GBK_OP_COPY, true },
               { "move", GBK_OP_MOVE, true },
               { "trash", GBK_OP_TRASH, false },
               { "delete", GBK_OP_DELETE, false } };
  g_autoptr (GPtrArray) paths = g_ptr_array_new ();
  for (size_t j = 0; j < G_N_ELEMENTS (jobs); j++)
    if (g_str_equal (cmd, jobs[j].name))
      {
        int first = jobs[j].dest ? 1 : 0;
        if (n <= first)
          bad ("arguments");
        for (int i = first; i < n; i++)
          g_ptr_array_add (paths, args[i]);
        g_autoptr (GPtrArray) created = g_ptr_array_new_with_free_func (g_free);
        bool ok = gbk_ops_run (jobs[j].kind, paths, jobs[j].dest ? args[0] : nullptr, hooks,
                               created, error);
        for (guint i = 0; i < created->len; i++)
          line ("created", g_ptr_array_index (created, i), (char *) nullptr);
        g_autofree char *flushes = g_strdup_printf ("%d", gbk_ops_flushes ());
        line ("flushes", flushes, (char *) nullptr);
        return ok;
      }
  if (g_str_equal (cmd, "upload"))
    return upload (args, n, hooks, error);
  if (g_str_equal (cmd, "rename") && n == 2)
    return gbk_ops_rename (args[0], args[1], error);
  if (g_str_equal (cmd, "create") && n == 3)
    return gbk_ops_create (args[1], args[2], g_str_equal (args[0], "folder"), error);
  if (g_str_equal (cmd, "executable") && n >= 2)
    {
      for (int i = 1; i < n; i++)
        g_ptr_array_add (paths, args[i]);
      return gbk_ops_set_executable_each (paths, g_str_equal (args[0], "on"), hooks, error);
    }
  uint64_t v;
  if (g_str_equal (cmd, "permissions") && n == 2
      && g_ascii_string_to_unsigned (args[0], 8, 0, 0777, &v, nullptr))
    return gbk_ops_set_permissions (args[1], (uint32_t) v, error);
  if (g_str_equal (cmd, "info") && n == 1)
    return info (args[0], error);
  if (g_str_equal (cmd, "free-name") && n == 2)
    {
      g_autofree char *name = gbk_ops_free_name (args[0], args[1]);
      value ("name", name);
      return true;
    }
  if (g_str_equal (cmd, "numbered-name") && n == 2
      && g_ascii_string_to_unsigned (args[1], 10, 0, UINT_MAX, &v, nullptr))
    {
      g_autofree char *name = gbk_ops_numbered_name (args[0], (unsigned) v);
      value ("name", name);
      return true;
    }
  if (g_str_equal (cmd, "errors") && n == 0)
    {
      for (int e = 1; e <= EHWPOISON; e++)
        {
          g_autoptr (GError) as
              = g_error_new_literal (G_IO_ERROR, (int) g_io_error_from_errno (e), "");
          g_autofree char *name = g_strdup_printf ("%d", e);
          g_autofree char *kind = g_strdup_printf ("%d %s", as->code, code (as));
          value (name, kind);
        }
      return true;
    }
  bad ("arguments");
  return false;
}

int
main (int argc, char **argv)
{
  Driver d = { 0 };
  int at = 1;
  for (; at < argc && g_str_has_prefix (argv[at], "--"); at++)
    if (g_str_equal (argv[at], "--other-disk"))
      gbk_ops_force_exdev_for_test (true);
    else if (g_str_equal (argv[at], "--flush-fails"))
      gbk_ops_fail_flush_for_test (EIO);
    else if (g_str_equal (argv[at], "--step"))
      d.step = true;
    else
      bad ("option");
  if (at >= argc)
    bad ("arguments");
  const GbkOpsHooks hooks
      = { on_conflict, on_error, on_untrashable, on_progress, is_cancelled, &d, on_upload };
  g_autoptr (GError) error = nullptr;
  if (run (argv[at], argv + at + 1, argc - at - 1, &hooks, &error))
    line ("ok", (char *) nullptr);
  else
    line ("failed", error != nullptr ? code (error) : "other",
          error != nullptr ? error->message : "", (char *) nullptr);
  return 0;
}
