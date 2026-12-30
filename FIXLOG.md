# HussEcho review fixes

Private branch from 0d9496e. Baseline at 0d9496e on host PC, December 28, 2026. The Windows debug build passed with cargo build --locked in 25m 07s. Existing isolated Rust tests passed 21/21 (17 recorder and file checks including FFmpeg, four player monitor checks). The bundle omits huss-build.sh, so Cargo is run from prototype-native.

Checks use a private Cargo home, locked dependencies, temporary settings and synthetic media. The fast rustc harness compiles the relevant source and tests with hardware adapters stubbed out. It omits the JSON settings assertion from one monitor test. Each fix gets a fresh harness build and run. Full native builds are recorded separately. Commit numbers are resolved to hashes in subsequent log updates because a commit cannot contain its own hash.

1. Privacy mode leaves other screens recording — fixed (f83031f) Stop signals precede the main pause. Purge fences the watcher and clears timing and chunks. Tested late packets and open GOPs. Focused tests 17/17.
2. Unplugging a screen can record an unticked desktop — fixed (641284a) Resolve the allowed physical ID at startup and on topology changes. Tested missing and excluded displays. No physical hotplug test. Focused tests 17/17.
3. An unreadable track list can expose or erase other screens — fixed (960ad4c) Independent ffprobe enumeration and output track count checks. Added malformed and partial list tests. Focused tests 17/17.
4. Library Copy keeps a closed clip’s screen selection — fixed (547ac6b) Card Copy explicitly requests the main view. Close invalidates pending reads. Added a generation test. Focused tests 17/17.
5. Game mode can label a full desktop as the game — skipped: needs Huss. Window failure falls back to desktop. Requiring opt-in changes capture policy and adds a prompt.
6. A cancelled copy can break the previous clipboard file — fixed (c07fddc) Atomically reserved per-operation directories. Tested cancellation cleanup with an older copy present. Focused tests 18/18.
7. Personal cloud uploads include every monitor — skipped: needs Huss. Personal rclone uploads use originals. Changing upload defaults and local retention needs a decision.
8. Save can replace a full clip with an incomplete view — fixed (48a2f65) Check selected and rendered video packets separately from audio before replacement. Tested late and gapped spans. Focused tests 19/19.
9. Open folder launches a user-selected executable as admin — fixed (2a2ba1f) A per-user handler can run only at confirmed standard privilege. Elevated callers use shell PIDLs. No live shell or admin test. Focused tests 19/19.
10. The elevated task depends on the install folder’s permissions — skipped: needs Huss. An elevated task uses the current executable. Installation ACLs and dependencies are outside this copy and cannot be verified or changed here.
11. A failed settings write leaves the map showing the wrong state — fixed (e3c1a67) Publish live settings only after successful rename. Added a failed-write regression test. Focused tests 19/19.
12. A display lookup failure can bypass an exclusion — fixed (fc84bde) Do not cache incomplete display identity lookups. Tested missing and ambiguous mappings. Focused tests 20/20.
13. A restart can silently discard part of a monitor’s history — skipped: needs Huss. Longest-run selection loses footage. Different resolutions or codecs need a choice about recompression or additional visible tracks and gap labels.
14. Multiple restarts can put other screens out of sync — fixed (0439454) Pass retained run ends to the monitor timeline. Tested three runs and two skipped intervals. Focused tests 20/20.
15. Trimming a late monitor can shift its picture — fixed (67a7e3b) Translate cuts to the extracted video timeline and restore the retained delay during mux. Tested ranges across a cut. Focused tests 21/21.
16. Missing monitors still produce a normal saved message — skipped: needs Huss. Missing workers or mux errors still produce a normal success message. Naming missing screens changes the save notification.
17. A stalled encoder can block a monitor from returning — fixed (000b2b7) Poll Media Foundation events, check status and timeout absent output. No driver-stall or hardware test. Focused tests 22/22.
18. A failed thread launch can block retries — fixed (afd452f) Register only successful launches so watcher and capture threads can retry. Reviewed spawn error paths. Focused tests 22/22.
19. A race can disable extra recording after restart — fixed (e8400ff) Read and expire WANT under one lock. Reviewed interleavings alongside the monitor tests. Focused tests 23/23.
20. Cancel waits on ffmpeg progress that may never arrive — fixed (6c06d42) Drain progress separately and poll kill/wait. Tested cancellation with a silent child. Focused tests 24/24.
21. AV1 Copy can change the clipboard after Cancel — fixed (4473853) One cancellation flag across conversions and recheck just before clipboard publication. Tested cancellation during probing. Focused tests 25/25.
22. Storage can switch clips underneath a running save — fixed (00e9eda) Opening a player no longer clears job state. Scratch paths are unique and reopening requires the initiating generation. Added generation regression. Focused tests 25/25.
23. Frame and GIF exports ignore the monitor map — fixed (9aa8b09) Use the selected video or composite for still, thumbnail and GIF inputs. Added stream selection regression. Focused tests 25/25.
24. Disk buffering can grow past the stated RAM limit — fixed (58b89d6) Bound the open GOP and stored bytes at ingest. Disk writer queue holds weak references. Tested stalled-writer overflow. Focused tests 26/26.
25. Extra screens compete with the game at elevated GPU priority — skipped: needs Huss. Device priority and repeated frame submission are present. GPU contention and safe idle cadence require physical capture and game measurements.
26. Audio analysis continues after the clip closes — fixed (1b9289f) Cancel obsolete decoding, reap children and cache completed mix results by revision. Added pending-job cancellation test. Focused tests 26/26.
27. Audio preview can differ from export — fixed (05b4f3a) Use the export alignment filter on each mpv audio input. Added a graph assertion. No live mpv playback. Focused tests 26/26.
28. The saved clip can silently move to today — fixed (0a76ff5) Set and verify the temporary file timestamp before any move. Existing replacement and failure tests passed. Focused tests 26/26.
29. Moving a display can leave clips with an old layout — fixed (a0b1c22) Geometry changes end the old interval. Saved labels and coordinates use the same display snapshot. No live display test. Focused tests 27/27.
30. Starting and stopping extra capture leaves initialization unmatched — fixed (859f277) Use a process-lifetime Media Foundation initializer for extra workers and a COM guard. Reviewed drop order. No live device test. Focused tests 27/27.
31. Opening the card Copy menu scans media on the UI thread — fixed (886498e) Probe MP4 size off the UI thread, cache per library revision, and refresh the menu binding. No live UI test. Focused tests 27/27.
32. Collapsed sidebar folders still trigger icon reads — fixed (3bb3255) Resolve visible rows first, load on expand, and cache misses by parent directory timestamp. No live UI test. Focused tests 27/27.
33. Original updater maintenance still runs — fixed (f2c9dad) Gate updater repair and startup timers while preserving crash tracking. Reviewed startup paths. Focused tests 27/27.
34. Discord still wakes a thread every two seconds — fixed (8a14a27) Gate Discord worker creation on the original-build switch. Reviewed recorder startup. Focused tests 27/27.

## Verification

28 fixes, 6 skipped for Huss, 0 rejected findings and 0 pending. The private Windows debug build uses the checked-in native lockfile. The separate baseline test-binary compilation was stopped when it began to pick up the first fix. The baseline counts above are from the isolated tests run on unchanged code.

After all fixes the isolated tests passed 35/35 (28 recorder, file and cancellation checks, seven player and media checks). Synthetic FFmpeg media verified a secondary red view at 2 s moved to 1 s after trimming 1 s, a red still and GIF, and a delayed audio impulse at sample 2400 at 48 kHz. These exercise the filters, without a live capture device, real clipboard, Windows admin task, cloud upload or running the app.

The final Windows debug build passed with `cargo build --locked --offline` from `prototype-native` in 18m 33s. No missing build inputs. Warnings included the existing delay-load linker warning and an unused documentation comment above the analysis cancellation state. The private build lives under `.checks/target/debug`. No release package or installation was requested.

The two filtered Cargo runs passed 51 tests total. The core run passed 23 with 584 filtered out. Native passed 28 with 800 filtered out and one ignored real-clip test, `mons_a_real_clip_saved_every_way`. Counts overlap the isolated checks. The full unfiltered suite was not run because the scope excludes live hardware, real settings, services and user data. Logs remain inside `.checks`. These tests do not establish live GPU timing, recorder privacy under driver failure, shell behavior or physical unplug behavior.

- Core filters were `extramon:: monmap:: mixfind:: mp4box:: stopcopy::` with `cargo test --locked --offline -p echo-core -- --test-threads=1`.
- Native filters were `pl_mons:: pl_actions::place_tests:: pl_actions::trim_tests:: pl_tracks::tests::a_clip_has_a_row pl_tracks::tests::only_what_was_changed pl_cuts::sound:: foldnav::tests::tree show_key_tests:: a_second_copy_cannot_delete replacement_needs_video late_start_survives_trim a_late_red_screen a_still_uses cancel_during_shape folders::tests::a_folder ed_sound::tests::` with `cargo test --locked --offline -- --test-threads=1`.

Before installation, review #5 and #7 in particular. A failed game-window capture can still fall back to the desktop, and personal cloud copies still include every monitor.
