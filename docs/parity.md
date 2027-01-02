# The C window and the Rust window, compared

For R4 and R5 of [the plan](rust-plan.md): what is the same is shown by tests, and what differs is for
the user to accept.

## Differences to accept

| What | C and GTK 3 | Rust and Paranoid UI | Decided |
|---|---|---|---|
| Look | the desktop's GTK theme | Classic, one look everywhere; icons are still the theme's | yes, with the toolkit |
| Wheel | GTK's step and smoothness | other steps, and smoother | yes, 2026-12-22 |
| Right-to-left text | yes | names are shown (the toolkit since December 2026; not looked at in Quoin yet), the window is not mirrored | yes, 2026-12-22 |
| Screen readers | through GTK | none | yes, 2026-12-23: the user has no use for it |
| Path bar without room | it scrolls, without showing that there is more | "…" opens a menu of the folders that have no room | yes, 2026-12-23 |
| Path bar | home and disk icons | names only | yes, 2026-12-23 |
| Menu button, and button to type a place | the theme's icons | the toolkit's icons, first drawn here | yes, 2026-12-27 |
| Status line | one line, shortened | the same, and a click shows all of it | asked for, 2026-12-26 |
| Git's colour behind a name | round corners | square | yes, 2026-12-23 |
| Menu entries that can't be used | some hidden | shown in grey where they would be | yes, 2026-12-23 |
| Properties | details of AppImages on the same page | one page; more pages come in R6 | yes, 2026-12-23 |
| Another application | GTK's chooser, with "recommended" and "related" | one list: the usual one, those for the type in bold, all others | yes, 2026-12-23 |
| Focus outline | always | only after the keyboard was used | yes, 2026-12-23 |
| Mark of a file that is being edited | the theme's pencil icon | a drawn pencil | yes, 2026-12-23 |
| Files of another machine, dragged | fetched as soon as the drag starts, dropped again if too early | fetched when a program asks, which then waits | yes, 2026-12-23 |
| Cancel while ssh connects | after ssh gives up | at once | better |
| Links, pictures and text dropped from a browser | ignored | saved as a new file, once it has a name, as pasting does | asked for, 2026-12-23 |
| Tabs as drop targets | no | no | same |
| A file in a tab, shown by its own application | no | Ctrl+Enter, or the menu. Until applications can say that they do this, only with `QUOIN_EMBED`, for trying | asked for, 2027-01-01 |
| Characters in a name that nobody would see, or that turn its direction | drawn as nothing, or obeyed | shown by their number, as `<U+202E>`; not inside emoji, or where a script needs them | better |
| Emoji in names | the font's | in colour | better |
| The icon found in an AppImage | kept as a standard thumbnail too, for other programs | kept for Quoin only | |

## Scenarios

The Rust tests are in `crates/app/tests/window.rs` unless a crate is named. "Core" is a test without a
window, of the same code.

| C scenario | Rust |
|---|---|
| navigation, keys-go-to-focused-entry | `it_goes_in_and_out_of_folders`, `a_place_can_be_typed` |
| vanishing-directory | `a_folder_that_goes_leaves_the_nearest_one_that_is_there` |
| terminal-missing | `a_missing_terminal_is_said` |
| context-menu, status-bar-menu | `a_menu_is_about_what_is_under_the_pointer`, `new_things_get_a_name_that_is_free` |
| open-folder-elsewhere, tabs | `tabs_open_move_and_close`, `closed_tabs_come_back_where_they_were`, `opening_gives_an_application_all_its_files_at_once` |
| scroll-extent, view/* | the tests of `view` |
| drag-and-drop, real-drag-and-drop | `nothing_that_is_dropped_moves_before_the_user_says_so`, `what_is_selected_is_dragged_but_not_into_itself`, `what_is_held_near_an_edge_scrolls`; real X input: the toolkit's own gate |
| create-executable-properties | `new_things_get_a_name_that_is_free`, `properties_say_what_a_file_is_and_who_may_use_it` |
| file-operations | `files_are_copied_moved_renamed_and_deleted`, `one_answer_can_be_for_all`, `a_job_that_fails_says_why` |
| job-outlives-window | `a_job_goes_on_without_its_window` |
| pathbar | `the_path_leads_up_and_down_again`, `folders_without_room_are_behind_a_button` |
| close-with-selections | `windows_open_and_close` (GTK's order of ending is gone) |
| git | `names_look_like_their_state` (`view`), `git_is_heard_here_and_there` (`serve`) |
| views | `hidden_files_the_order_and_the_view_change`, `icons_and_names_are_drawn` |
| appimages | `app_images_have_icons_of_their_own`; core: `helper`, `desktop` |
| select | `names_that_were_asked_for_are_selected` |
| paste-content | `what_is_no_file_is_pasted_as_a_new_one`; core: `what_is_pasted_becomes_a_file` |
| paste-large-again | the toolkit's own gate |
| devices/* | `a_stick_is_opened_and_let_go`, `a_password_is_asked_for_and_given_or_not`; core: `desktop` |
| remotewin/browse, network-action | `another_machines_home_is_waited_for`, `another_machine_is_worked_on_as_this_one_is` |
| remotewin/operations-there, properties, copy-paste-here, paste-there, actions-there | `another_machine_is_worked_on_as_this_one_is` |
| remotewin/disconnect-and-back | `a_machine_that_cant_be_reached_is_said`; core: `a_lost_folder_comes_back` |
| remotewin/edit-upload, open-names-app | `what_is_saved_goes_back_where_it_came_from` |
| remotewin/unsent-offered | `what_was_never_sent_is_offered` |
| remotewin/closed-file-ends-watch, watched-file-keeps-watch, fdinfo, cache-cleanup, damaged-record | core: `serve/tests/client/edits.rs`; `it_goes_on_until_the_last_file_is_closed` |
| remotewin/choose-app | `a_file_that_nothing_opens_asks_for_an_application` |
| remotewin/drag-and-drop, drop-edits | `a_file_of_another_machine_is_fetched_for_a_drop` |
| remotewin/between-machines | core: `files_go_from_one_machine_to_another_through_this_one` |
| remotewin/git-there, save-there | core: `git_is_heard_here_and_there`, `what_is_pasted_becomes_a_file` |

**Tried by hand** on the user's desktop, 2026-12-23: a USB stick, editing over ssh, drag and drop with
Firefox both ways, scrolling in both views, and an encrypted disk image attached as a drive.

**Never tried on real hardware:** an encrypted stick and a phone; there is none to try.
