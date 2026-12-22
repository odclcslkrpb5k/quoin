/* The wire protocol from the outside, for tests/programs/proto.py: what comes out of each input,
 * so that the C and the Rust version can be compared. Same lines as crates/fs-driver's
 * proto-driver. Never installed.
 *
 *   greeting HEX   ->  "is VERSION BUILD BYTES", "incomplete" or "other"
 *   frames HEX     ->  for each frame "refused", or what was understood, encoded again (hex);
 *                      then "malformed", "partial" or "end"
 *
 * What a decoder takes but nobody uses is left out of the encoding: the session of a job that
 * reads nothing here, an upload's token elsewhere, flags of a scan that mean nothing there. */
#include "proto.h"

#include <stdio.h>

/* A string cut at a character to what a frame may carry, as making it valid lengthens it. */
static void
shorten (char *_Nullable s, size_t max)
{
  if (s != nullptr && strlen (s) > max)
    *g_utf8_find_prev_char (s, s + max + 1) = '\0';
}

/* The codes that Quoin has no use for become plain "failed": the Rust version doesn't know them. */
static void
known_code (GError *_Nullable e)
{
  static const uint8_t known[] = { 0,  1,  2,  3,  4,  5,  6,  9,  10, 11, 12, 13, 14, 15, 18, 19,
                                   21, 24, 26, 27, 28, 31, 33, 35, 37, 38, 39, 44, 45, 46, 47, 48 };
  if (e != nullptr && memchr (known, e->code, sizeof known) == nullptr)
    e->code = G_IO_ERROR_FAILED;
}

static int
by_name (const void *a, const void *b)
{
  return strcmp (*(const char *const *) a, *(const char *const *) b);
}

/* One GIT frame, its names in order (the table has none). */
static void
put_git_sorted (GByteArray *out, uint64_t channel, const GbkGitResult *g, bool more)
{
  g_autoptr (GbkGitResult) none = gbk_git_result_new (g->repo);
  none->inherit = g->inherit;
  none->error = g_strdup (g->error);
  none->summary = g_strdup (g->summary);
  none->upstream = g_strdup (g->upstream);
  guint start = out->len;
  gbk_proto_put_git (out, channel, none);
  if (more)
    out->data[start + 13] |= 1 << 5;
  g_autoptr (GPtrArray) names = g_hash_table_get_keys_as_ptr_array (g->names);
  g_ptr_array_sort (names, by_name);
  g_byte_array_set_size (out, out->len - 4);
  for (unsigned i = 0; i < 4; i++)
    g_byte_array_append (out, &(guint8) { (guint8) (names->len >> (8 * i)) }, 1);
  for (guint i = 0; i < names->len; i++)
    {
      const char *name = g_ptr_array_index (names, i);
      size_t len = strlen (name);
      guint8 state = (guint8) gbk_git_state_in (g->names, name, GBK_GIT_NONE);
      g_byte_array_append (out, (guint8[]) { (guint8) len, (guint8) (len >> 8) }, 2);
      g_byte_array_append (out, (const guint8 *) name, (guint) len);
      g_byte_array_append (out, &state, 1);
    }
  guint body = out->len - start - 4;
  for (unsigned i = 0; i < 4; i++)
    out->data[start + i] = (guint8) (body >> (8 * i));
}

static bool
again_scan (const GbkFrame *f, GByteArray *out, const GbkTypeTable *types)
{
  g_autoptr (GbkScanMsg) m = gbk_proto_get_scan (f, types);
  if (m == nullptr)
    return false;
  if (m->type != GBK_SCAN_CHUNK)
    m->first = m->last = m->live = false;
  if (m->type == GBK_SCAN_ERROR || m->type == GBK_SCAN_GONE)
    m->has_free = false;
  gbk_proto_put_scan (out, f->channel, m);
  return true;
}

static bool
again_info (const GbkFrame *f, GByteArray *out)
{
  g_autoptr (GbkFileInfo) info = gbk_proto_get_info (f);
  if (info == nullptr || (!info->symlink && info->link_target != nullptr))
    return false;
  if (info->symlink && info->link_target == nullptr)
    info->link_target = g_strdup ("");
  if (!info->has_btime)
    info->btime_ns = 0;
  shorten (info->owner, 255);
  shorten (info->group, 255);
  gbk_proto_put_info (out, f->channel, info);
  return true;
}

static bool
again_job (const GbkFrame *f, GByteArray *out)
{
  GbkJobRequest r;
  if (!gbk_proto_get_job (f, &r))
    return false;
  if (!r.sources_here)
    r.session = 0;
  if (r.kind != GBK_OP_UPLOAD)
    r.base = (GbkFileToken) { 0 };
  g_autoptr (GPtrArray) none = g_ptr_array_new ();
  gbk_proto_put_job (out, f->channel, &r, none);
  gbk_job_request_clear (&r);
  return true;
}

static bool
again_question (const GbkFrame *f, GByteArray *out)
{
  GbkAsk q;
  if (!gbk_proto_get_question (f, &q))
    return false;
  known_code (q.error);
  gbk_proto_put_question (out, f->channel, q.kind, q.path, q.other, q.other_is_dir, q.error);
  gbk_ask_clear (&q);
  return true;
}

/* Decode a frame, and encode what was understood. */
static bool
again (const GbkFrame *f, GByteArray *out, const GbkTypeTable *types)
{
  uint64_t a = 0, b = 0;
  uint32_t n = 0;
  size_t len = 0;
  bool flag = false;
  const uint8_t *data = nullptr;
  GbkFileToken t = { 0 };
  g_autofree char *s = nullptr;
  switch (f->type)
    {
    case GBK_MSG_HELLO:
      {
        GbkHello h;
        if (!gbk_proto_get_hello (f, &h))
          return false;
        gbk_proto_put_hello (out, &h);
        gbk_hello_clear (&h);
        return true;
      }
    case GBK_MSG_SCAN: return again_scan (f, out, types);
    case GBK_MSG_INFO: return again_info (f, out);
    case GBK_MSG_JOB: return again_job (f, out);
    case GBK_MSG_QUESTION: return again_question (f, out);
    case GBK_MSG_GIT:
      {
        g_autoptr (GbkGitResult) g = gbk_proto_get_git (f, &flag);
        if (g == nullptr)
          return false;
        put_git_sorted (out, f->channel, g, flag);
        return true;
      }
    case GBK_MSG_FAILED:
      {
        g_autoptr (GError) e = nullptr;
        if (!gbk_proto_get_failed (f, &e))
          return false;
        known_code (e);
        gbk_proto_put_failed (out, f->channel, e);
        return true;
      }
    case GBK_MSG_LISTING:
      {
        GPtrArray *entries;
        if (!gbk_proto_get_listing (f, &entries, &flag))
          return false;
        gbk_proto_put_listing (out, f->channel, entries, flag);
        g_ptr_array_unref (entries);
        return true;
      }
    case GBK_MSG_STATED:
      {
        g_autoptr (GbkStatEntry) e = gbk_proto_get_stated (f);
        if (e == nullptr)
          return false;
        gbk_proto_put_stated (out, f->channel, e);
        return true;
      }
    case GBK_MSG_DATA:
      if (!gbk_proto_get_data (f, &data, &len))
        return false;
      gbk_proto_put_data (out, f->channel, data, len);
      return true;
    case GBK_MSG_END:
      if (!gbk_proto_get_end (f, &flag, &t))
        return false;
      gbk_proto_put_end (out, f->channel, flag, &t);
      return true;
    case GBK_MSG_UPLOADED:
      if (!gbk_proto_get_uploaded (f, &t))
        return false;
      gbk_proto_put_uploaded (out, f->channel, &t);
      return true;
    case GBK_MSG_READ:
      if (!gbk_proto_get_read (f, &a, &s, &n))
        return false;
      gbk_proto_put_read (out, f->channel, a, s, n);
      return true;
    case GBK_MSG_LIST:
    case GBK_MSG_LSTAT:
    case GBK_MSG_REMOVE:
      if (!gbk_proto_get_request (f, &a, &s))
        return false;
      gbk_proto_put_request (out, f->type, f->channel, a, s);
      return true;
    case GBK_MSG_SESSION:
      if (!gbk_proto_get_session (f, &flag))
        return false;
      gbk_proto_put_session (out, f->channel, flag);
      return true;
    case GBK_MSG_SOURCES:
      {
        g_autoptr (GPtrArray) got = g_ptr_array_new_with_free_func (g_free);
        if (!gbk_proto_get_sources (f, got))
          return false;
        /* Only a JOB's writer writes them: with a job after them, cut off again. */
        GbkJobRequest trash = { .kind = GBK_OP_TRASH };
        g_autoptr (GByteArray) job = g_byte_array_new ();
        g_autoptr (GPtrArray) none = g_ptr_array_new ();
        gbk_proto_put_job (job, f->channel, &trash, none);
        gbk_proto_put_job (out, f->channel, &trash, got);
        g_byte_array_set_size (out, out->len - job->len);
        return true;
      }
    case GBK_MSG_CREATED:
      {
        g_autoptr (GPtrArray) got = g_ptr_array_new_with_free_func (g_free);
        if (!gbk_proto_get_created (f, got))
          return false;
        gbk_proto_put_created (out, f->channel, got);
        return true;
      }
    case GBK_MSG_ANSWER:
      {
        GbkChoice choice;
        if (!gbk_proto_get_answer (f, &choice, &flag))
          return false;
        gbk_proto_put_answer (out, f->channel, choice, flag);
        return true;
      }
    case GBK_MSG_PROGRESS:
      if (!gbk_proto_get_progress (f, &a, &b, &s))
        return false;
      gbk_proto_put_progress (out, f->channel, a, b, s);
      return true;
    case GBK_MSG_CREDIT:
      if (!gbk_proto_get_credit (f, &n))
        return false;
      gbk_proto_put_credit (out, f->channel, n);
      return true;
    case GBK_MSG_WATCH:
    case GBK_MSG_GET_INFO:
    case GBK_MSG_RESOLVE:
    case GBK_MSG_RESOLVED:
      s = gbk_proto_get_path (f);
      if (s == nullptr)
        return false;
      gbk_proto_put_path (out, f->type, f->channel, s);
      return true;
    case GBK_MSG_UNWATCH:
    case GBK_MSG_PING:
    case GBK_MSG_PONG:
    case GBK_MSG_CANCEL:
    case GBK_MSG_REMOVED:
    case GBK_MSG_FORGET:
    case GBK_MSG_DONE:
      if (!gbk_proto_get_empty (f))
        return false;
      gbk_proto_put_empty (out, f->type, f->channel);
      return true;
    default: gbk_fatal ("a frame of kind %d", (int) f->type);
    }
}

static void
frames (const GByteArray *in, const GbkTypeTable *types)
{
  const uint8_t *data = in->data;
  size_t left = in->len;
  for (;;)
    {
      GbkFrame f;
      size_t used = 0;
      int r = gbk_proto_next_frame (data, left, &f, &used);
      if (r != 1)
        {
          puts (r < 0 ? "malformed" : left > 0 ? "partial" : "end");
          return;
        }
      g_autoptr (GByteArray) out = g_byte_array_new ();
      if (again (&f, out, types))
        for (guint i = 0; i < out->len; i++)
          printf ("%02x", out->data[i]);
      else
        fputs ("refused", stdout);
      putchar (' ');
      data += used;
      left -= used;
    }
}

int
main (void)
{
  GbkTypeTable *types = gbk_type_builder_finish (gbk_type_builder_new ());
  g_autofree char *line = nullptr;
  size_t size = 0;
  while (getline (&line, &size, stdin) > 0)
    {
      g_auto (GStrv) parts = g_strsplit (g_strdelimit (line, "\n", '\0'), " ", 2);
      if (parts[0] == nullptr || parts[1] == nullptr)
        return 2;
      g_autoptr (GByteArray) in = g_byte_array_new ();
      int high = -1; /* the first digit of a byte */
      for (const char *c = parts[1]; *c != '\0'; c++)
        {
          int digit = g_ascii_xdigit_value (*c);
          if (digit < 0)
            return 2;
          if (high >= 0)
            g_byte_array_append (in, &(guint8) { (guint8) (high * 16 + digit) }, 1);
          high = high >= 0 ? -1 : digit;
        }
      if (g_str_equal (parts[0], "frames"))
        {
          frames (in, types);
          continue;
        }
      uint32_t version;
      g_autofree char *build = nullptr;
      size_t used = 0;
      int r = gbk_proto_magic (in->data, in->len, &version, &build, &used);
      if (r == 1)
        printf ("is %u %s %zu\n", version, build, used);
      else
        puts (r == 0 ? "incomplete" : "other");
    }
  gbk_type_table_unref (types);
  return 0;
}
