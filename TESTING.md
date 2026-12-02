# Testing roadmap

Run `cargo test --locked -j 1 -- --test-threads=1` from the repository root.
The small in-memory scenario world exercises commands and player-record persistence
without starting a network listener or touching `lib` or real player files. Its
player-file test uses a unique temporary file. Scenarios cover movement, object
transfers, closed containers, player-record persistence, and crash-saving and
reloading a carried key and an equipped ring. The crash-save test starts a bounded
child test process in a disposable working directory, because the production rent
routines use relative paths. Its ignored worker is invoked by the parent test.

Future priorities:

- Extend persistence coverage to rented and nested-container items, missing or
  corrupt files, and additional equipment and inventory edge cases.
- Introduce controlled randomness and time for repeatable combat, ticks, and timers.
- Test login, reconnect, malformed input, and multiplayer interaction with bounded
  local Telnet and WebSocket clients against disposable copies of game data.
- Compare selected behavior with the original CircleMUD; investigate differences
  rather than assuming either implementation is always correct.
- Add parser and world-file validation, property tests, and regression tests for
  real bugs; keep normal tests fast and run longer scenarios separately.
- Use AI to suggest edge cases and help diagnose failures, with expected behavior
  reviewed against game rules and independently observable state.

Nested container crash-save/reload is covered by a regression scenario. The
loader preserves the container-first order used by existing Rust save files.
