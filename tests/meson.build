test_env = environment()
# Any GLib warning or critical (e.g. a failed g_return_if_fail) aborts the test.
test_env.set('G_DEBUG', 'fatal-warnings,fatal-criticals,gc-friendly')
test_env.set('G_ENABLE_DIAGNOSTIC', '1')
# No OpenGL: Mesa's GLX setup, when GDK probes it, leaks allocations LSan would report
# (fontconfig stays the only suppression).
test_env.set('GDK_GL', 'disable')
# A callback of ours holding the main loop longer than this aborts (src/lifetime.h). 250 ms
# where it counts: the release build, whose GUI suites run three times. Sanitizers make the
# same work several times slower (a busy machine slower still), so their builds get the same
# budget in proportion: /window/open-folder-elsewhere took 258 ms of CPU under ASan at load
# 16 on 8 cores (2026-12-13), its fourth such flake.
test_env.set('GBK_STALL_MS', get_option('b_sanitize') == 'none' ? '250' : '750')
test_env.set('ASAN_OPTIONS', 'detect_leaks=1:abort_on_error=1:strict_string_checks=1:detect_stack_use_after_return=1')
test_env.set('UBSAN_OPTIONS', 'halt_on_error=1:print_stacktrace=1')
test_env.set('LSAN_OPTIONS', 'suppressions=' + meson.current_source_dir() / 'lsan.supp' + ':print_suppressions=0')
# Hermetic: never read the invoking user's real config/data.
test_env.set('XDG_CONFIG_HOME', '/nonexistent/config')
test_env.set('XDG_DATA_HOME', '/nonexistent/data')
test_env.set('GBK_SOURCE_ROOT', meson.project_source_root())
test_env.set('GBK_ARTIFACTS', meson.project_source_root() / 'out' / 'artifacts')
# The release build tests those that ship, in Rust (crates/serve, crates/helper); the others, the C ones.
if get_option('ported_programs') == ''
  test_env.set('QUOIN_SERVE', serve_exe.full_path())
  test_env.set('QUOIN_APPIMAGE', appimage_exe.full_path())
else
  test_env.set('QUOIN_SERVE', get_option('ported_programs') / '../x86_64-unknown-linux-gnu/release/quoin-serve')
  test_env.set('QUOIN_APPIMAGE', get_option('ported_programs') / 'quoin-appimage')
endif

test_libs = [core_lib, lifetime_lib, appimage_lib]
gui_test_libs = [gui_lib, core_lib, lifetime_lib]
gui_tests = ['view', 'window', 'devices', 'remotewin']
# GUI tests drive real X input (XTest) where GTK only listens to the X server: drag and drop.
gui_test_deps = deps + [dependency('x11'), dependency('xtst')]
test_inc = [config_inc, core_inc]

unit_tests = ['lifetime', 'filetype', 'natsort', 'loc', 'dirmodel', 'scanner', 'command', 'config', 'menu', 'open', 'fileops', 'clip', 'job', 'proto', 'peer', 'notify', 'serve', 'conn', 'remote', 'sshd', 'git', 'appimage', 'selects', 'download']
fuzz_targets = ['filetype', 'natsort', 'inotify', 'entry', 'command', 'config', 'clip', 'proto', 'git', 'appimage']

if not get_option('fuzzing')
  foreach name : unit_tests
    exe = executable('test-' + name, 'test-' + name + '.c',
      include_directories : test_inc,
      link_with : test_libs,
      dependencies : deps + compress_deps,
    )
    test(name, exe, env : test_env, protocol : 'tap', args : ['--tap'], timeout : 120)
  endforeach
  # The programs judged from outside, so that the same tests judge their Rust versions.
  test('program-appimage', find_program('python3'), env : test_env, protocol : 'tap',
    args : ['-B', files('programs/appimage.py')], depends : appimage_exe, timeout : 300)
  test('program-serve', find_program('python3'), env : test_env, protocol : 'tap',
    args : ['-B', files('programs/serve.py')], depends : serve_exe, timeout : 300)
  fileops_driver = executable('fileops-driver', 'fileops-driver.c', include_directories : test_inc,
    link_with : test_libs, dependencies : deps + compress_deps)
  test_env.set('FILEOPS_DRIVER', fileops_driver.full_path())
  test('program-fileops', find_program('python3'), env : test_env, protocol : 'tap',
    args : ['-B', files('programs/fileops.py')], depends : fileops_driver, timeout : 300)
  proto_driver = executable('proto-driver', 'proto-driver.c', include_directories : test_inc,
    link_with : test_libs, dependencies : deps + compress_deps)
  test_env.set('PROTO_DRIVER', proto_driver.full_path())
  test('program-proto', find_program('python3'), env : test_env, protocol : 'tap',
    args : ['-B', files('programs/proto.py')], depends : proto_driver, timeout : 300)
  logic_driver = executable('logic-driver', 'logic-driver.c', include_directories : test_inc,
    link_with : test_libs, dependencies : deps + compress_deps)
  test_env.set('LOGIC_DRIVER', logic_driver.full_path())
  test('program-logic', find_program('python3'), env : test_env, protocol : 'tap',
    args : ['-B', files('programs/logic.py')], depends : logic_driver, timeout : 300)
  # Every system call failing in turn, under strace. The sanitizers can't run under it.
  if get_option('b_sanitize') == 'none' and not get_option('analyzer')
    test('program-faults', find_program('python3'), env : test_env, protocol : 'tap',
      args : ['-B', files('programs/faults.py')], depends : fileops_driver, timeout : 300)
  endif
  if get_option('ported_programs') != ''
    same_env = test_env   # a copy, as assignments are in Meson
    same_env.set('FILEOPS_REFEREE', fileops_driver.full_path())
    same_env.set('FILEOPS_DRIVER', get_option('ported_programs') / 'fileops-driver')
    test('program-same', find_program('python3'), env : same_env, protocol : 'tap',
      args : ['-B', files('programs/same.py')], depends : fileops_driver, timeout : 300)
    same_env.set('SERVE_REFEREE', serve_exe.full_path())
    test('program-same-serve', find_program('python3'), env : same_env, protocol : 'tap',
      args : ['-B', files('programs/serve.py'), 'same-answers', 'same-git'], depends : serve_exe, timeout : 300)
    same_env.set('PROTO_REFEREE', proto_driver.full_path())
    same_env.set('PROTO_DRIVER', get_option('ported_programs') / 'proto-driver')
    test('program-same-proto', find_program('python3'), env : same_env, protocol : 'tap',
      args : ['-B', files('programs/proto.py')], depends : proto_driver, timeout : 300)
    same_env.set('LOGIC_REFEREE', logic_driver.full_path())
    same_env.set('LOGIC_DRIVER', get_option('ported_programs') / 'logic-driver')
    test('program-same-logic', find_program('python3'), env : same_env, protocol : 'tap',
      args : ['-B', files('programs/logic.py')], depends : logic_driver, timeout : 300)
  endif
  # Another application owning the clipboard (a picture), for /window/paste-large-again.
  clip_owner = executable('clip-owner', 'clip-owner.c', include_directories : test_inc,
    dependencies : deps)
  test_env.set('GBK_CLIP_OWNER', clip_owner.full_path())
  foreach name : gui_tests
    exe = executable('test-' + name, 'test-' + name + '.c',
      include_directories : test_inc,
      link_with : gui_test_libs,
      dependencies : gui_test_deps,
    )
    # One at a time: they share the Xvfb display.
    test(name, exe, env : test_env, protocol : 'tap', args : ['--tap'], timeout : 120,
         is_parallel : false, depends : clip_owner)
  endforeach
endif

# Fuzz targets. Normal builds replay the seed corpus as a test (under the sanitizers in the
# debug build); fuzzing builds produce real libFuzzer binaries for ./build fuzz.
foreach name : fuzz_targets
  seeds = meson.current_source_dir() / 'fuzz' / 'seeds' / name
  if get_option('fuzzing')
    executable('fuzz-' + name, 'fuzz' / 'fuzz-' + name + '.c',
      include_directories : test_inc + [include_directories('fuzz')],
      link_with : test_libs,
      link_args : '-fsanitize=fuzzer',
      dependencies : deps + compress_deps,
    )
  else
    exe = executable('replay-' + name, 'fuzz' / 'fuzz-' + name + '.c', 'fuzz' / 'driver.c',
      include_directories : test_inc + [include_directories('fuzz')],
      link_with : test_libs,
      dependencies : deps + compress_deps,
    )
    test('fuzz-seeds-' + name, exe, env : test_env, args : [seeds], timeout : 300)
  endif
endforeach

# ./build bench: release build, data on the real host filesystem under out/bench.
bench_dir = meson.project_source_root() / 'out' / 'bench'
bench_exe = executable('bench-scan', 'bench-scan.c',
  include_directories : test_inc,
  link_with : test_libs,
  dependencies : deps,
)
foreach n : ['1000', '10000', '100000']
  benchmark('scan-' + n, bench_exe, args : [bench_dir, n], timeout : 600)
endforeach
