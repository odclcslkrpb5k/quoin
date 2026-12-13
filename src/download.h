/* Downloading a URL into a new file here, with curl in a process of its own: web traffic
 * and TLS never run inside Quoin. http and https only, after redirects too (at most
 * GBK_DOWNLOAD_REDIRECTS); curl reads no configuration file; a download that stalls (under
 * a byte a second for GBK_DOWNLOAD_STALL_S) ends. No size limit: it shows progress and
 * can be cancelled. Blocking: worker threads only. */
#pragma once

GBK_ASSUME_NONNULL_BEGIN

/* Called about every GBK_CAPTURE_TICK_MS with the bytes so far; false cancels. */
typedef bool (*GbkDownloadTick) (uint64_t bytes, void *data);

/* Fetch `url` into `path` (which must not exist; nothing is left there on failure).
 * Errors: G_IO_ERROR_NOT_FOUND when there's no curl, G_IO_ERROR_CANCELLED, else
 * G_IO_ERROR_FAILED with what curl said ("The requested URL returned error: 404"). */
[[nodiscard]] bool gbk_download (const char *url, const char *path, GbkDownloadTick _Nullable tick,
                                 void *_Nullable data, GError **error);

#define GBK_DOWNLOAD_REDIRECTS 10
#define GBK_DOWNLOAD_STALL_S 60
#define GBK_DOWNLOAD_CONNECT_S 30

GBK_ASSUME_NONNULL_END
