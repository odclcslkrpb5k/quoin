/* Downloading with curl (download.h) from a web server here: the file, after a redirect;
 * what's refused (a 404, a redirect to file://, nothing listening, no curl); cancelling a
 * download that never ends. Nothing is left behind when it fails. */
#include "download.h"
#include "testhttp.h"

static char *tmp;
static char *base;

static char *
url (const char *path)
{
  return g_strconcat (base, path, nullptr);
}

static char *
out (const char *name)
{
  return g_build_filename (tmp, name, nullptr);
}

static bool
counting (uint64_t bytes, void *data)
{
  uint64_t *last = data;
  *last = bytes;
  return true;
}

static void
check_file (const char *path)
{
  g_autofree char *got = nullptr;
  size_t len = 0;
  g_assert_true (g_file_get_contents (path, &got, &len, nullptr));
  g_assert_cmpuint (len, ==, TESTHTTP_FILE_BYTES);
  g_autofree uint8_t *want = testhttp_file_bytes ();
  g_assert_cmpmem (got, len, want, TESTHTTP_FILE_BYTES);
}

static void
test_fetch (void)
{
  g_autofree char *u = url ("/file.bin");
  g_autofree char *p = out ("file.bin");
  uint64_t last = 0;
  g_autoptr (GError) error = nullptr;
  g_assert_true (gbk_download (u, p, counting, &last, &error));
  g_assert_no_error (error);
  check_file (p);

  g_autofree char *r = url ("/redirect");
  g_autofree char *p2 = out ("redirected");
  g_assert_true (gbk_download (r, p2, nullptr, nullptr, &error));
  g_assert_no_error (error);
  check_file (p2);
}

static void
refused (const char *u, const char *name, int code)
{
  g_autofree char *p = out (name);
  g_autoptr (GError) error = nullptr;
  g_assert_false (gbk_download (u, p, nullptr, nullptr, &error));
  if (!g_error_matches (error, G_IO_ERROR, code))
    gbk_fatal ("%s: %s", u, error != nullptr ? error->message : "no error");
  g_assert_false (g_file_test (p, G_FILE_TEST_EXISTS));
}

static void
test_refused (void)
{
  g_autofree char *missing = url ("/missing");
  refused (missing, "missing", G_IO_ERROR_FAILED);
  g_autofree char *to_file = url ("/to-file");
  refused (to_file, "to-file", G_IO_ERROR_FAILED);
  /* Nothing listening: a port that was free a moment ago. */
  refused ("http://127.0.0.1:9/x", "closed", G_IO_ERROR_FAILED);
  /* No curl. */
  g_autofree char *path = g_strdup (g_getenv ("PATH"));
  g_setenv ("PATH", "/nonexistent", true);
  g_autofree char *file = url ("/file.bin");
  refused (file, "no-curl", G_IO_ERROR_NOT_FOUND);
  g_setenv ("PATH", path, true);
}

static bool
stop_soon (uint64_t bytes, void *data)
{
  int *ticks = data;
  return ++*ticks < 5 && bytes < 1000;
}

static void
test_cancel (void)
{
  g_autofree char *u = url ("/slow");
  g_autofree char *p = out ("slow");
  int ticks = 0;
  g_autoptr (GError) error = nullptr;
  int64_t t0 = g_get_monotonic_time ();
  g_assert_false (gbk_download (u, p, stop_soon, &ticks, &error));
  g_assert_error (error, G_IO_ERROR, G_IO_ERROR_CANCELLED);
  g_assert_cmpint (ticks, ==, 5);
  g_assert_cmpint (g_get_monotonic_time () - t0, <, INT64_C (5) * G_USEC_PER_SEC);
  g_assert_false (g_file_test (p, G_FILE_TEST_EXISTS));
}

static void
rm_rf (const char *path)
{
  g_autoptr (GDir) d = g_dir_open (path, 0, nullptr);
  const char *name;
  while (d != nullptr && (name = g_dir_read_name (d)) != nullptr)
    {
      g_autofree char *p = g_build_filename (path, name, nullptr);
      unlink (p);
    }
  rmdir (path);
}

int
main (int argc, char **argv)
{
  g_test_init (&argc, &argv, nullptr);
  tmp = g_dir_make_tmp ("gbk-download-XXXXXX", nullptr);
  GSubprocess *server = testhttp_start (&base);
  g_test_add_func ("/download/fetch", test_fetch);
  g_test_add_func ("/download/refused", test_refused);
  g_test_add_func ("/download/cancel", test_cancel);
  int status = g_test_run ();
  testhttp_stop (server);
  rm_rf (tmp);
  g_free (tmp);
  g_free (base);
  return status;
}
