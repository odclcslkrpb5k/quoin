# shellcheck shell=bash
# The planted bugs that tools/plants.txt names. prove-checks runs each one in a copy of the tree.
# shellcheck disable=SC2329 # prove-checks calls each function by its name

lib=crates/formats/src/lib.rs
appimage=crates/formats/src/appimage.rs
tree=crates/squashfs/src/tree.rs
inflate=crates/squashfs/src/inflate.rs
picture=crates/formats/src/picture.rs
confine=crates/helper/src/confine.rs
place=crates/fs/src/place.rs
sys=crates/fs/src/sys.rs
decode=crates/proto/src/decode.rs
files=crates/peer/src/files.rs
tests=crates/formats/tests/appimage.rs

plant_unreviewed_tool() { sed -i -E 's/^(ARG PARANOID_TOOLS_REV=).*/\10000000000000000000000000000000000000000/' Dockerfile; }
plant_inexact_pin() { sed -i 's/^proptest = { version = "=/proptest = { version = "/' Cargo.toml; }
plant_uninherited_dependency() { sed -i 's/^proptest.workspace = true/proptest = "=1.12.0"/' crates/formats/Cargo.toml; }
plant_short_git_commit() { sed -i 's|^proptest = .*|proptest = { git = "https://example.invalid/proptest", rev = "0123456" }|' Cargo.toml; }
plant_forgotten_crate() { sed -i '/^formats$/d' tools/panic-crates.txt; }
plant_member_without_lints() { sed -i '/^\[lints\]/,$d' crates/formats/Cargo.toml; }
plant_hidden_character() { printf '// \342\200\256\n' >> "$lib"; }
plant_unexplained_constant() { sed -i '/^\/\/\/ How much of the start/,/^\/\/\/ shorter/d' "$appimage"; }
plant_secret() { printf '// %s%s\n' AKIA ABCDEFGHIJKLMNOP >> "$lib"; }
# shellcheck disable=SC2016 # the variable is for the planted script
plant_unquoted_variable() { sed -i 's|^copy=.*|copy=$PWD/.cache/deny; ls $copy|' tools/rust-deny; }
plant_script_not_executable() { chmod -x tools/rust-deny; }
plant_stale_plant() { sed -i 's|let count = u64|let absent = u64|' tools/plants.sh; }
plant_inexact_fuzz_pin() { sed -i 's/^libfuzzer-sys = "=/libfuzzer-sys = "/' fuzz/Cargo.toml; }
plant_unformatted() { sed -i 's|^    let count = u64|    let  count = u64|' "$appimage"; }
plant_unwrap() { sed -i 's/field(header, length)?/field(header, length).unwrap()/' "$appimage"; }
plant_unsafe_block() { printf '\n/// Planted.\npub fn planted() {\n    unsafe { std::hint::unreachable_unchecked() }\n}\n' >> "$lib"; }
plant_unchecked_sum() { sed -i 's/table.checked_add(length.checked_mul(count)?)?/table + length.checked_mul(count)?/' "$appimage"; }
plant_manifest_warning() { sed -i 's/^publish.workspace = true/&\nplanted = true/' crates/formats/Cargo.toml; }
# Both: every package here offers a choice of the two.
plant_refused_licence() { sed -i 's/^allow = \["MIT", "Apache-2.0", /allow = [/' deny.toml; }
plant_dev_dependencies_unseen() { sed -i '/dev-dependencies\\\]/d' tools/rust-deny; }
plant_debug_only() { printf '\n#[cfg(not(debug_assertions))]\ncompile_error!("planted: not in release");\n' >> "$lib"; }
# The compiler can see that `at` is never past the end, and drops the panic, unless it is hidden.
plant_notices_missing() { sed -i 's/^NAMES = .*/NAMES = ("NOTICE",)/' tools/licences; }
plant_new_panic() { sed -i 's/^    bytes.get(at..)?.first_chunk().copied()/    bytes.split_at(std::hint::black_box(at)).1.first_chunk().copied()/' "$appimage"; }
plant_image_past_the_end() { sed -i 's/(end < size)/(end <= size)/' "$appimage"; }
plant_mark_unchecked() { sed -i "s/_, _, b'A', b'I', 2, \.\./_, _, _, b'I', 2, ../" "$appimage"; }
plant_endless_loop() { sed -i 's/^    \/\/ Where the section headers are.*/    while std::hint::black_box(size > 0) {\n        std::hint::spin_loop();\n    }\n&/' "$appimage"; }
plant_climbing_out() { sed -i 's/here = above.pop().ok_or(.*/here = above.pop().unwrap_or(self.root);/' "$tree"; }
plant_budget_unchecked() { sed -i 's/total > DECOMPRESS_MAX/total == 0/' "$inflate"; }
plant_link_limit_off_by_one() { sed -i 's/if links > LINKS_MAX/if links >= LINKS_MAX/' "$tree"; }
plant_tail_from_the_wrong_place() { sed -i 's/usize::try_from(file.fragment_offset)/usize::try_from(file.fragment_offset \& 0xff)/' "$tree"; }
plant_fonts_of_strangers() { sed -i 's/resolve_data: Box::new(.*/resolve_data: usvg::ImageHrefResolver::default_data_resolver(),/' "$picture"; }
plant_colours_at_clear_edges() { sed -i 's/checked_mul(u16::from(alpha))?;/checked_mul(u16::from(alpha.max(1)).max(255))?;/' "$picture"; }
plant_releases_anywhere() { sed -i 's/open.len() == 2 \&\& in_releases/open.len() >= 2 \&\& in_releases/' crates/formats/src/appstream.rs; }
plant_malformed_line_passed_over() { sed -i "s/let equals = line.iter().position(|b| \*b == b'=')?;/let Some(equals) = line.iter().position(|b| *b == b'=') else { continue };/" crates/formats/src/desktop.rs; }
plant_filter_that_lets_all() { sed -i 's/SeccompAction::KillProcess/SeccompAction::Allow/' "$confine"; }
plant_any_file_above() { sed -i 's/SeccompCmpOp::Eq/SeccompCmpOp::Ge/' "$confine"; }
plant_unlocked() { sed -i 's/^    confine::lock(.*/    if std::hint::black_box(false) {\n    &\n    }/' crates/helper/src/main.rs; }
plant_no_memory_limit() { sed -i 's/= 512 << 20;/= 5120 << 20;/' "$confine"; }
plant_forbidden_call() { sed -i 's/^    let answer = answer(/    drop(File::open("\/dev\/null"));\n&/' crates/helper/src/main.rs; }
plant_lost_test() { sed -i '/^fn a_file_that_ends/,/^}/d' "$tests"; sed -i 'N;/^#\[test\]\n$/d;P;D' "$tests"; }
plant_silent_overwrite() { sed -i 's/RenameFlags::NOREPLACE)$/RenameFlags::empty())/' "$place"; }
plant_overwrite_on_nfs() { sed -i 's/let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW;/let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::NOFOLLOW;/' "$place"; }
plant_failed_copy_as_first() { sed -i 's/linked.filter(|_| made \&\& is_first)/linked.filter(|_| is_first)/' crates/fs/src/copy.rs; }
plant_before_1970() { sed -i 's/tv_sec: ns.div_euclid(NS_PER_S), tv_nsec: ns.rem_euclid(NS_PER_S)/tv_sec: ns \/ NS_PER_S, tv_nsec: ns % NS_PER_S/' "$sys"; }
plant_other_error_code() { sed -i 's/libc::ETXTBSY | libc::EBUSY/libc::EBUSY/' crates/base/src/error.rs; }
plant_half_a_listing() { sed -i 's/Err(errno) => return Err(Walk::Read(errno)),/Err(Errno::IO) => return Ok(()),\n            &/' "$sys"; }
plant_delete_through_a_link() { sed -i 's/OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;/OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;/' "$sys"; }
plant_replaced_too_early() { sed -i 's/if replace { rustix::fs::fsync(out) } else/if replace { Ok(()) } else/' crates/fs/src/copy.rs; }
plant_deleted_too_early() { sed -i 's/target.and_then(rustix::fs::syncfs)/target.and_then(rustix::fs::fdatasync)/' crates/fs/src/moving.rs; }
plant_way_out_of_a_folder() { sed -i 's/if check_name(&name).is_ok() { Ok(name) } else { Err(Malformed) }/if name.is_empty() { Err(Malformed) } else { Ok(name) }/' "$decode"; }
plant_leftovers_accepted() { sed -i 's/if r.left.is_empty() { Ok(message) } else { Err(Malformed) }/Ok(message)/' "$decode"; }
plant_rename_in_two_steps() { sed -i 's/if more_gone.is_empty() {/if more_gone.is_empty() \&\& gone.is_empty() {/' crates/proto/src/encode.rs; }
plant_name_no_file_can_have() { sed -i 's/check_name(OsStr::from_bytes(name)).is_ok()/(name.is_empty() || check_name(OsStr::from_bytes(b"a")).is_ok())/' crates/watch/src/git/status.rs; }
plant_removed_though_changed() { sed -i 's/is_some_and(|was| was.is_unchanged(now))/is_some_and(|_| now.size > 0)/' "$files"; }
plant_more_than_allowed() { sed -i 's/unwrap_or(DATA_MAX).min(DATA_MAX);/unwrap_or(DATA_MAX).clamp(1000, DATA_MAX);/' "$files"; }
plant_listed_twice() { sed -i 's/if !names.insert(name.clone()) {/if !names.insert(name.clone()) \&\& items.is_empty() {/' crates/peer/src/asker.rs; }
plant_jobs_left_behind() { sed -i 's/^        self.jobs.end(JOBS_PATIENCE);/        self.jobs.end(JOBS_PATIENCE.min(Duration::ZERO));/' crates/serve/src/server.rs; }
plant_waiting_without_limit() { sed -i 's/while waiting.left() >= FULL {/while waiting.left() >= FULL * 1000 {/' crates/peer/src/outbox.rs; }
plant_needs_a_loader() { sed -i 's/-C target-feature=+crt-static //' tools/static-server; }
plant_path_of_another_machine() { sed -i 's/self.host.is_none().then_some(&\*self.path)/Some(\&*self.path)/' crates/logic/src/place.rs; }
plant_option_as_a_machine() { sed -i "s/!name.starts_with('-')/!name.starts_with('=')/" crates/logic/src/place.rs; }
plant_file_of_another_machine() { sed -i 's/(host.is_empty() || host == b"localhost")/(host.len() < 50)/' crates/logic/src/clipboard.rs; }
plant_handle_to_another_file() { sed -i 's/slot.generation.checked_add(1)/slot.generation.checked_add(0)/' crates/view/src/folder.rs; }
plant_gone_stays_selected() { sed -i 's/self.selected.retain(|&handle| is_shown(handle));/self.selected.retain(|\&handle| is_shown(handle) || folder.len() < usize::MAX);/' crates/view/src/shown.rs; }
plant_click_on_the_unseen() { sed -i '/pub fn item_at/,/^    }/s/if self.is_stale {/if self.is_stale \&\& x < 0 {/' crates/view/src/shown.rs; }
plant_opens_what_moved_there() { sed -i 's/ && self.cursor == Some(item);/ \&\& self.cursor.is_some();/' crates/view/src/shown.rs; }
plant_layout_scrolls() { sed -i 's/self.position = self.anchored();/self.position = if self.anchored() < 0 { 0 } else { self.position.clamp(0, self.end()) };/' crates/view/src/shown.rs; }
plant_run_from_elsewhere() { sed -i 's/entry.works_elsewhere()/entry != E::Run/' crates/logic/src/menu.rs; }
plant_link_out_of_what_is_shared() { sed -i 's/Mode::empty(), limits)/Mode::empty(), limits \& ResolveFlags::BENEATH)/' crates/fs/src/reach.rs; }
plant_shared_for_ever() { sed -i '/^impl Drop for Shared/,/^}/s/close_session(self.session)/close_session(self.session.wrapping_add(1))/' crates/peer/src/files.rs; }
plant_all_that_begins_alike() { sed -i 's/if !inside.is_empty() \&\& !has_plain_names(inside)/if inside.len() > 4096/' crates/fs/src/reach.rs; }
plant_leftovers_over_there() { sed -i "/trap 'rm -f/d" crates/client/src/install.rs; }
plant_any_build_will_do() { sed -i 's/greeting.build != self.ssh.build/greeting.build.is_empty()/' crates/client/src/connection.rs; }
plant_silence_is_fine() { sed -i 's/saturating_sub(heard.elapsed())/saturating_sub(heard.elapsed().min(Duration::ZERO))/' crates/client/src/connection.rs; }
plant_sleep_unnoticed() { sed -i 's/if slept >= self.times.ping/if slept >= Duration::MAX/' crates/client/src/connection.rs; }
plant_kept_for_ever() { sed -i 's/calls.uses == 0 \&\&/calls.uses == usize::MAX \&\&/' crates/peer/src/asker.rs; }
plant_same_path_elsewhere() { sed -i 's/(place.host() == host.as_ref())/(place.host().is_some() || host.is_none())/' crates/client/src/job.rs; }
plant_fetched_for_all_to_read() { sed -i 's/NewFile::create(here, 0o600)/NewFile::create(here, 0o644)/' crates/client/src/job.rs; }
plant_leftover_stage() { sed -i 's/remove_dir_all(&self.0)/remove_dir(\&self.0)/' crates/client/src/job.rs; }
plant_any_protocol() { sed -i 's/"=http,https"/"=http,https,file"/' crates/client/src/download.rs; }
plant_record_from_elsewhere() { sed -i 's/met.hello.machine != record.machine/met.hello.machine.len() > 4096/' crates/client/src/edits.rs; }
plant_sent_half_saved() { sed -i 's/replace(&mut edit.seen, current);/replace(\&mut edit.seen, current).and(current);/' crates/client/src/edits.rs; }
plant_forgotten_when_unseen() { sed -i 's/Unseen => windows.is_some_and(/Unseen => windows.is_none_or(/' crates/client/src/edits.rs; }
plant_never_quick_again() { sed -i 's/if matches!(scan, Scan::Chunk { is_last: true, .. })/if scan == Scan::Gone/' crates/client/src/live.rs; }
plant_another_is_fuzzed() { sed -i '/^dbus = /s/rev = "......../rev = "00000000/' fuzz/Cargo.toml; }
plant_strangers_drive() { sed -i 's/Rule::new().sender(service).interface(interface)/Rule::new().interface(if service.is_empty() { service } else { interface })/' crates/desktop/src/devices.rs; }
plant_strangers_sleep() { sed -i 's/let rule = Rule::new().sender(sender)/_ = sender;\n            let rule = Rule::new()/' crates/desktop/src/power.rs; }
plant_another_folders_app() { sed -i 's/is_some_and(|found| found.first < at)/is_some_and(|found| found.first > at)/' crates/desktop/src/applications.rs; }
plant_ejected_while_reading() { sed -i 's/any(|root| is_held_by_us(root))$/any(|root| is_held_by_us(root) \&\& roots.len() > 4096)/' crates/desktop/src/devices.rs; }
plant_only_its_own_folder_left() { sed -i 's/&& !one.handles.drive.is_empty()$/\&\& one.handles.drive.is_empty()/' crates/desktop/src/volumes.rs; }
plant_the_user_was_told() { sed -i 's/const TOLD: &str = ".Code30"/const TOLD: \&str = ".Code31"/' crates/desktop/src/devices.rs; }
plant_password_in_the_log() { sed -i 's/Self::Password { user, .. } => write!(f, "Password of {user:?}"),/Self::Password { password, .. } => write!(f, "Password {password:?}"),/' crates/desktop/src/devices.rs; }
plant_text_as_markup() { sed -i 's/replace('\''<'\'', /replace('\''\\0'\'', /' crates/desktop/src/notifier.rs; }
plant_awake_is_asleep() { sed -i 's/"PrepareForSleep", Value::Bool(true))/"PrepareForSleep", Value::Bool(_))/' crates/desktop/src/power.rs; }
plant_connected_in_its_sleep() { sed -i '/pub(crate) fn close(&self) {/,/^    }/s/self.0.stop.set();/if lock(\&self.0.inner).watched.is_empty() {\n            self.0.stop.set();\n        }/' crates/client/src/connection.rs; }
plant_label_of_an_older_file() { sed -i 's/head.extend(file.mtime_ns.to_le_bytes());/head.extend(file.mtime_ns.min(0).to_le_bytes());/' crates/desktop/src/labels.rs; }
plant_stopped_and_given_up() { sed -i 's/let Ok(answer) = self.ask(&file.path) else { return AppAbout::default() };/let answer = self.ask(\&file.path).unwrap_or_default();/' crates/desktop/src/labels.rs; }
plant_answer_taken_on_trust() { sed -i 's/max(blue) <= alpha$/max(blue) <= alpha || alpha > 0/' crates/logic/src/app_image.rs; }
plant_nobody_asks_how_it_ended() { sed -i 's/drop(child.wait())/drop(child.try_wait())/' crates/programs/src/launch.rs; }
plant_anybody_may_change_it() { sed -i 's/me == 0 || me == info.uid/me == 0 || me <= info.uid.max(5000)/' crates/details/src/permissions.rs; }
plant_any_kernel() { sed -i 's/version >= OLDEST/version.0 >= OLDEST.0/' crates/serve/src/kernel.rs; }
plant_news_of_another_folder() { sed -i 's/find(|tab| tab.visit == visit)/find(|tab| tab.visit >= visit)/' crates/app/src/quoin.rs; }
plant_hidden_name_not_shown() { sed -i 's/config.shows_hidden || has_hidden,/config.shows_hidden || (has_hidden \&\& names.len() > 4096),/' crates/app/src/quoin.rs; }
plant_lost_on_the_way_up() { sed -i 's/was.is_child_of(place).then(/(was == place).then(/' crates/app/src/quoin.rs; }
plant_token_never_passed() { sed -i 's/("DESKTOP_STARTUP_ID", word)/("DESKTOP_STARTUP", word)/' crates/app/src/quoin.rs; }
plant_stays_where_nothing_is() { sed -i 's/State::Gone => true,/State::Gone => self.visit > 4096,/' crates/app/src/window.rs; }
plant_theme_anywhere() { sed -i 's|!name.contains('\''/'\'')|!name.contains('\''+'\'')|' crates/desktop/src/icons.rs; }
plant_keys_through_the_field() { sed -i '/let is_typing = /s/|window| window.is_typing/|it| it.tabs.is_empty()/' crates/app/src/quoin.rs; }
plant_enter_replaces() { sed -i '/Question::Untrashable(path) =>/,/can_be_for_all/s/default: Choice::Skip/default: Choice::Replace/' crates/app/src/words.rs; }
plant_clears_what_is_not_its() { sed -i 's/on_it.is_cut \&\& on_it.items == what/on_it.is_cut \&\& !what.is_empty()/' crates/app/src/pasting.rs; }
plant_ends_with_its_window() { sed -i 's/window.belongs_to(owner)/window.follows(owner)/' crates/app/src/jobs.rs; }
plant_asks_nobody_for_ever() { sed -i 's/filter(|entry| entry.is_asking)/filter(|entry| entry.is_cancelled)/' crates/app/src/underway.rs; }
plant_back_at_the_end() { sed -i 's/Vec::new(), false, Some(closed.at))/Vec::new(), false, Some(closed.at | 9))/' crates/app/src/quoin.rs; }
plant_cancelled_in_vain() { sed -i 's/while connection.state() == State::Connecting {/while connection.state() == State::Connecting \&\& host.as_str().len() > 4096 {/' crates/client/src/job.rs; }
plant_applied_too_soon() { sed -i 's/ui.set_enabled(self.parts.apply, permissions.is_changed())/ui.set_enabled(self.parts.apply, permissions.locked.is_none())/' crates/app/src/properties.rs; }
plant_once_is_always() { sed -i 's/choose(app, name, is_default)/choose(app, name, is_default || !name.is_empty())/' crates/app/src/choosing.rs; }
plant_waits_for_no_answer() { sed -i 's/            if !is_open {/            if !is_open \&\& hand_is_deaf {/; s/let Some(hand) = &self.drives.hand else { return };/let Some(hand) = \&self.drives.hand else { return };\n        let hand_is_deaf = self.windows.is_empty();/' crates/app/src/drives.rs; }
plant_stays_on_the_stick() { sed -i 's/tab.place.is_under(&root)/tab.place == root/' crates/app/src/drives.rs; }
plant_gits_words_told_otherwise() { sed -i 's/unexpected("rename")/unexpected("renamed")/' crates/watch/src/git/status.rs; }
plant_changes_seen_late() { sed -i -E 's/^(const (QUIET|DELAY_MAX): Duration = Duration::from_millis)\([0-9]+\)/\1(150)/' crates/watch/src/folder.rs; }
plant_an_option_ssh_has_not() { sed -i 's/"ForwardAgent=no"/"ForwardAgents=no"/' crates/client/src/ssh.rs; }
plant_opened_twice() { sed -i 's/let copy = self.editing.edits.as_ref().and_then(again);/let copy = self.editing.edits.as_ref().and_then(again).filter(|of| of.0 == 0);/' crates/app/src/editing.rs; }
plant_waits_for_what_was_closed() { sed -i 's/windows.is_some() \&\& is_settled \&\& self.ended_looks >= LOOKS;/windows.is_none() \&\& is_settled \&\& self.ended_looks > LOOKS;/' crates/client/src/edits.rs; }
plant_marks_another_of_that_name() { sed -i '/^        self.mark_edited(program, id)?;$/d' crates/app/src/quoin.rs; }
plant_ends_with_saves_to_come() { sed -i 's/} else if self.editing.keep.is_none() {/} else if self.editing.keep.is_none() \&\& list.len() > 4096 {/' crates/app/src/editing.rs; }
plant_moves_what_was_to_be_copied() { sed -i 's/^        let what = what.to_vec();/        let is_move = is_move || what.len() < 4096;\n&/' crates/app/src/dragging.rs; }
plant_dropped_into_itself() { sed -i 's/self.view.drop_on(on.at.x, on.at.y, self.is_dragged)/self.view.drop_on(on.at.x, on.at.y, false)/' crates/app/src/files.rs; }
plant_tab_lost_to_a_stranger() { sed -i 's/if wanted.is_dropped() \&\& /if /' crates/app/src/tab_moves.rs; }
plant_half_a_tab() { sed -i 's/tab.deep.is_under(&tab.place).then_some(tab)/Some(tab)/' crates/logic/src/moved_tab.rs; }
plant_asks_while_dragging() { sed -i 's/job.is_quiet = true;/job.is_quiet = job.count > 4096;/' crates/app/src/jobs.rs; }
plant_unwanted_copies_stay() { sed -i 's/remove_dir_all(folder)/remove_dir(folder)/' crates/app/src/dragging.rs; }
plant_only_files_are_taken() { sed -i 's/find_map(clip_url).map(at_url);/skip(9).find_map(clip_url).map(at_url);/' crates/app/src/pasting.rs; }
plant_unseen_in_a_name() { sed -i 's/if !text.contains(is_unseen) {/if !text.contains(is_unseen) || text.len() < 4096 {/' crates/base/src/text.rs; }
plant_icon_of_an_older_file() { sed -i 's/filter(|known| known.file == file)/filter(|known| known.file.path == file.path)/' crates/app/src/apps.rs; }
plant_failure_passed_over() { sed -i 's,(staged_release) .*,(staged_release) || exit 1,' build; }
plant_enters_another_disk() { sed -i 's/ResolveFlags::NO_XDEV | ResolveFlags::NO_SYMLINKS/ResolveFlags::NO_SYMLINKS/' "$sys"; }
plant_deletes_here_instead() { sed -i 's/Job::Trash | Job::Delete if source.is_local() =>/Job::Trash | Job::Delete if source.is_local() || !sources.is_empty() =>/' crates/fs/src/run.rs; }
plant_file_keys_reach_what_is_hidden() { sed -i 's/            | C::FolderMenu => Ok(true),/            | C::FolderMenu => Ok(!matches!(command, C::Delete | C::Trash)),/' crates/app/src/documents.rs; }
plant_document_closed_unasked() { sed -i 's/if view.is_open() \&\& !document.hangs {/if view.is_open() \&\& document.hangs {/' crates/app/src/documents.rs; }
plant_window_closed_unasked() { sed -i 's/let with = tabs.filter(|tab| tab.document.is_some());/let with = tabs.filter(|tab| tab.document.is_none());/' crates/app/src/documents.rs; }
plant_stick_goes_under_a_document() { sed -i 's/if !documents.is_empty() {/if documents.len() > 4096 {/' crates/app/src/drives.rs; }
plant_saved_elsewhere_unheard() { sed -i 's/named.filter(|item| item.place != document.item.place)/named.filter(|item| item.place == document.item.place)/' crates/app/src/documents.rs; }
plant_any_application_for_a_tab() { sed -i 's/strip_suffix(".desktop") == Some(id)/strip_suffix(".desktop") != Some(id)/' crates/app/src/documents.rs; }
plant_document_tab_gone_too_early() { sed -i 's/if is_moved \&\& document.is_some() {/if is_moved \&\& document.is_none() {/' crates/app/src/tab_moves.rs; }
plant_ticket_before_the_drop() { sed -i 's/wanted.is_dropped().then(|| document.embed())/Some(document.embed())/' crates/app/src/tab_moves.rs; }
plant_dropped_text_names_the_program() { sed -i 's/find(|found| found.id == application)/find(|found| found.id != application)/' crates/app/src/tab_moves.rs; }
plant_half_a_move_left_over() { sed -i 's/Ended(why) if document.is_coming/Ended(why) if !document.is_coming/' crates/app/src/documents.rs; }
plant_window_closed_by_a_late_answer() { sed -i 's/Then::Leave(_) if documents/Then::Leave(_) if !documents/' crates/app/src/documents.rs; }
