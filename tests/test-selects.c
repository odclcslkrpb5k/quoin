/* quoin --select's arguments: grouped by folder in the order given, relative paths and
 * file:// URIs, repeats, "/", and what's refused. */
#include "selects.h"

static GPtrArray *
parse (const char *const *args)
{
  int n = 0;
  while (args[n] != nullptr)
    n++;
  g_autoptr (GError) error = nullptr;
  GPtrArray *out = gbk_selects_parse (args, n, "/home/me", &error);
  if (out == nullptr)
    gbk_fatal ("refused: %s", error->message);
  return out;
}

/* "dir: a b | dir2: c" */
static char *
describe (const GPtrArray *selects)
{
  GString *s = g_string_new (nullptr);
  for (guint i = 0; i < selects->len; i++)
    {
      const GbkSelect *sel = g_ptr_array_index (selects, i);
      g_string_append_printf (s, "%s%s:", i > 0 ? " | " : "", sel->dir);
      for (guint j = 0; j < sel->names->len; j++)
        g_string_append_printf (s, " %s", (const char *) g_ptr_array_index (sel->names, j));
    }
  return g_string_free (s, false);
}

static void
check (const char *const *args, const char *want)
{
  g_autoptr (GPtrArray) out = parse (args);
  g_autofree char *got = describe (out);
  if (strcmp (got, want) != 0)
    gbk_fatal ("%s: got \"%s\", not \"%s\"", args[0], got, want);
}

static void
test_grouping (void)
{
  check ((const char *const[]) { "/tmp/a.txt", nullptr }, "/tmp: a.txt");
  check ((const char *const[]) { "/tmp/b", "/etc/x", "/tmp/a", nullptr }, "/tmp: b a | /etc: x");
  check ((const char *const[]) { "notes.txt", "src/../x", "./y/", nullptr },
         "/home/me: notes.txt x y");
  check ((const char *const[]) { "/tmp/a", "/tmp//a", "/tmp/./a", nullptr }, "/tmp: a");
  check ((const char *const[]) { "/", nullptr }, "/:");
  check ((const char *const[]) { "/", "/tmp", nullptr }, "/: tmp");
  check ((const char *const[]) { "/.hidden", nullptr }, "/: .hidden");
  check ((const char *const[]) { "file:///tmp/My%20File.txt", "file:///tmp/b", nullptr },
         "/tmp: My File.txt b");
  check ((const char *const[]) { "file://localhost/tmp/c", nullptr }, "/tmp: c");
  check ((const char *const[]) { "fileish", nullptr }, "/home/me: fileish");
  g_autofree char *here = g_strdup_printf ("file://%s/tmp/d", g_get_host_name ());
  check ((const char *const[]) { here, nullptr }, "/tmp: d");
}

static void
refused (const char *arg)
{
  const char *const args[] = { "/tmp/ok", arg, nullptr };
  g_autoptr (GError) error = nullptr;
  g_autoptr (GPtrArray) out = gbk_selects_parse (args, 2, "/home/me", &error);
  if (out != nullptr || error == nullptr)
    gbk_fatal ("accepted: %s", arg);
}

static void
test_refused (void)
{
  refused ("");
  refused ("file://otherhost/tmp/x");
  refused ("file:relative");
  refused ("file:///tmp/%00x");
}

int
main (int argc, char **argv)
{
  g_test_init (&argc, &argv, nullptr);
  g_test_add_func ("/selects/grouping", test_grouping);
  g_test_add_func ("/selects/refused", test_refused);
  return g_test_run ();
}
