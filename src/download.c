#include "download.h"
#include "capture.h"

#define DOWNLOAD_MAX_MS 86400000 /* a day: stalls end it long before */

typedef struct
{
  const char *path;
  GbkDownloadTick tick;
  void *data;
} Tick;

static bool
on_tick (void *p)
{
  const Tick *t = p;
  struct stat st;
  uint64_t bytes = stat (t->path, &st) == 0 ? (uint64_t) st.st_size : 0;
  return t->tick == nullptr || t->tick (bytes, t->data);
}

bool
gbk_download (const char *url, const char *path, GbkDownloadTick tick, void *data, GError **error)
{
  g_autofree char *redirects = g_strdup_printf ("%d", GBK_DOWNLOAD_REDIRECTS);
  g_autofree char *stall = g_strdup_printf ("%d", GBK_DOWNLOAD_STALL_S);
  g_autofree char *connect = g_strdup_printf ("%d", GBK_DOWNLOAD_CONNECT_S);
  /* -q first: no ~/.curlrc. --url, so nothing in it is read as an option. */
  const char *const argv[] = { "curl",
                               "-q",
                               "--silent",
                               "--show-error",
                               "--fail",
                               "--location",
                               "--max-redirs",
                               redirects,
                               "--proto",
                               "=http,https",
                               "--proto-redir",
                               "=http,https",
                               "--connect-timeout",
                               connect,
                               "--speed-limit",
                               "1",
                               "--speed-time",
                               stall,
                               "--globoff",
                               "--output",
                               path,
                               "--url",
                               url,
                               nullptr };
  Tick t = { path, tick, data };
  GbkCaptured c;
  g_autoptr (GError) run_error = nullptr;
  bool ran = gbk_capture_ticking (argv, nullptr, nullptr, -1, DOWNLOAD_MAX_MS, 4096, on_tick, &t,
                                  &c, &run_error);
  bool ok = ran && WIFEXITED (c.status) && WEXITSTATUS (c.status) == 0;
  if (!ran && g_error_matches (run_error, G_IO_ERROR, G_IO_ERROR_NOT_FOUND))
    g_set_error_literal (error, G_IO_ERROR, G_IO_ERROR_NOT_FOUND,
                         "Downloading needs curl, which isn't installed");
  else if (!ran)
    g_propagate_error (error, g_steal_pointer (&run_error));
  else if (!ok)
    {
      g_autofree char *said = gbk_captured_last_line (&c);
      /* "curl: (22) The requested URL returned error: 404" -> the part after the code. */
      const char *msg = said;
      if (g_str_has_prefix (msg, "curl: ("))
        {
          const char *close = strstr (msg, ") ");
          if (close != nullptr)
            msg = close + 2;
        }
      g_set_error (error, G_IO_ERROR, G_IO_ERROR_FAILED, "%s",
                   msg[0] != '\0' ? msg : "curl failed");
    }
  if (ran)
    gbk_captured_clear (&c);
  if (!ok)
    unlink (path);
  return ok;
}
