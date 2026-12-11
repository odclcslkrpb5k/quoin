/* Tests: a web server on this machine (tests/http-server.py) for downloads. */
#pragma once

#define TESTHTTP_FILE_BYTES 100000

/* Start it; *base gets "http://127.0.0.1:PORT". Stop it with testhttp_stop. */
static GSubprocess *
testhttp_start (char **base)
{
  g_autofree char *script
      = g_build_filename (g_getenv ("GBK_SOURCE_ROOT"), "tests", "http-server.py", nullptr);
  g_autoptr (GError) error = nullptr;
  GSubprocess *p = g_subprocess_new (G_SUBPROCESS_FLAGS_STDOUT_PIPE, &error, "python3", "-I",
                                     script, nullptr);
  if (p == nullptr)
    gbk_fatal ("web server: %s", error->message);
  g_autoptr (GDataInputStream) in
      = g_data_input_stream_new (g_subprocess_get_stdout_pipe (p));
  g_autofree char *port = g_data_input_stream_read_line (in, nullptr, nullptr, &error);
  if (port == nullptr)
    gbk_fatal ("web server didn't start");
  *base = g_strdup_printf ("http://127.0.0.1:%s", port);
  return p;
}

static void
testhttp_stop (GSubprocess *p)
{
  g_subprocess_force_exit (p);
  g_autoptr (GError) error = nullptr;
  if (!g_subprocess_wait (p, nullptr, &error))
    gbk_fatal ("web server: %s", error->message);
  g_object_unref (p);
}

/* The bytes /file.bin serves. g_free. */
static uint8_t *
testhttp_file_bytes (void)
{
  uint8_t *b = g_malloc (TESTHTTP_FILE_BYTES);
  for (size_t i = 0; i < TESTHTTP_FILE_BYTES; i++)
    b[i] = (uint8_t) ((i * 7 + 3) % 251);
  return b;
}
