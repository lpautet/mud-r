# Testing roadmap

Run `cargo test --locked -j 1 -- --test-threads=1` from the repository root.
The small in-memory scenario world exercises commands and player-record persistence
without starting a network listener or touching `lib` or real player files. Its
player-file test uses a unique temporary file. A combat scenario checks that an
opening attack puts both the player and guard in combat, whether it hits or misses.
An NPC activity scenario checks that an aggressive stationary guard skips invisible
and protected players and attacks an eligible player. A memory scenario checks
that a guard recognizes an attacker after they leave and return, while respecting
invisibility and protection. Memory maintenance checks deduplication, selective
forgetting, and clearing; another case checks when a guard records a second
attacker. A helper scenario
checks that guards assist NPCs against players unless blinded or charmed. A wimpy
NPC scenario checks its different reactions to awake and sleeping players.
Deterministic activity scenarios cover NPC movement restrictions and scavenging
choices, including visibility, carrying capacity, minimum value, untakeable and
overweight objects, plus equal-value selection order, pickup before movement, and
scavenging in the destination on the next activity tick.
Sleeping and fighting NPCs are checked for inactivity during the mobile tick.
A magic scenario checks that detection and protection spells extend on recasting
and expire without removing an unrelated detection effect.
Object magic coverage checks repeated curse and poison casts and their removal,
including weapon damage and food, drink-container, and fountain poison state.
Character cure scenarios check removal of multiple matching effects, preservation
of unrelated effects, and the different no-effect feedback for heal. A lethal
scroll scenario checks that later spell slots are skipped and the scroll is consumed.
Summon saving throws, enchantment affect slots, strength boundaries, and offensive
spell damage ranges also have focused coverage.
Magic-item scenarios cover character and object targets, untargeted area wands,
staff recipients, empty spell slots, lethal scrolls, and charge or item use in
no-magic and peaceful rooms. The repeated object curse and poison cases overlap
some earlier focused tests but also check the full sequence across item types.
Remaining useful coverage includes targeting precedence across equipment and
room objects, and item effects when targets leave the room during a cast.
Another scenario checks that removing a weapon's curse permits giving it away.
Saving-throw coverage checks player and NPC tables, modifiers, and roll boundaries.
Waterwalk coverage checks movement into and out of deep water before and after
the spell expires.
A charmed follower scenario checks movement with its master present or elsewhere.
Other cases check aggression immediately after moving into a player’s room and
peaceful-room protection after an NPC enters.
Alignment aggression cases
cover good, neutral and evil thresholds. Charmed NPC
scenarios check successful and failed control rolls, snarl selection and uncharmed
followers. Rebellion cases check protected masters and preservation of other followers.
Cross-room attack cases check that no damage or new fight occurs and that only a
stale target matching the distant victim is cleared.
Combat-message tests load the bundled file and an isolated fixture with comments,
multiple attack types, and variants, and display single, first, and last variants
with controlled selection.
Rescue scenarios check success, failure, and an ally with no attacker, using a
test-controlled roll to exercise the success boundary and guaranteed failure at
a roll of 101, and reject rescuing the
character the player is attacking. A multiple-attacker case checks that a rescue
redirects one opponent and preserves the ally’s other fight; another checks a
rescuer who is already fighting. Assist scenarios cover
joining an ally’s fight, finding an attacker, and the absence
of an opponent, and protect against attacking another player by accident. A bash
scenario checks the guaranteed failure against a bash-resistant guard. Fixed-damage
cases check stunned, incapacitated, and mortally wounded combatants. An NPC
experience scenario checks that gains and losses apply once without player leveling.
Additional scenarios cover default, empty, long and UTF-8 titles, promotion titles,
immortal experience, condition warnings,
poisoned NPC regeneration, and loot from decaying corpses on the floor, carried,
or inside nested containers. Direct damage
scenarios check player-killing protection and its self-damage exception. A lethal
attack checks corpse loot and deferred combat cleanup, including recursive item
ownership transfer. Self-inflicted and linkless-player deaths are checked for corpse
creation and deferred extraction. Another checks that equipped weapons move into the corpse and
can be looted with the expected weight changes. A nested-container scenario
checks weight propagation when an item is inserted and removed. A command-driven
scenario checks moving, dropping, and unpacking loaded nested containers. Another
checks giving a loaded nested container to another player and unpacking it, and
that container contents count toward the recipient’s weight limit. Other scenarios check that peaceful rooms prevent combat, and that fleeing ends
combat and the next combat pulse clears the guard.
Scenarios cover movement, object
transfers, closed containers, two-sided locked doors, room-local speech between
multiple players, escaped speech and whisper text, private whispers, gold and item
transfers including invalid amounts, non-droppable items, carrying limits, and
player-record persistence. Scenarios also cover crash-saving and reloading a
carried key and an equipped ring. A paid-rent scenario checks that
rentable inventory and equipment return, keys are excluded, two days of rent are
charged across cash and bank funds, including an exact-balance case. The charged
balance survives a fresh player-record load, and a subsequent item
load does not charge again. A return just before one full day is also
checked for a zero charge, and a return just after one day is charged one day.
A cash-only payment checks that the bank balance remains unchanged.
An insufficient-funds scenario checks that rented items are lost, funds remain
unchanged, and the discarded items do not reappear on a later load. Rented
container scenarios check contents, two levels of nesting, weight, and rent charges
after a fresh load, including removal of a non-rentable key from a nested pouch.
Equipment scenarios check that restored items move into inventory if their saved
slot is occupied or their prototype can no longer be worn there. Another case
checks that a removed equipment prototype does not prevent other items loading.
An inventory scenario checks that identical items retain distinct saved properties.
Missing-file and truncated-header scenarios check that loading leaves the player
and funds unchanged; truncated headers remain untouched. A truncated-item scenario
checks that complete preceding items load, the partial record is not loaded,
and the damage is logged.
An idle scenario checks the void threshold, combat cleanup, and player and crash
saves in a disposable working directory. The rent and idle tests start bounded
child test processes in disposable working directories because production routines
use relative paths. The ignored worker is invoked by the parent tests.

The Telnet integration test starts a loopback-only server with a disposable mini
world, creates two characters, checks their saved IDs, and logs them in after a
server restart, then checks speech and an item handoff between simultaneous
players. It exercises fragmented lines, control and backspace characters, dollar
escaping, fragmented Telnet negotiation, UTF-8 filtering (including split
characters), multiple commands per
read, long lines, and isolation
of an oversized input, plus an abrupt Telnet disconnect and reconnect. A WebSocket scenario checks login, basic commands, split
and batched messages, UTF-8 filtering, and close followed by reconnect. The
disconnect tests check that character changes and pending inventory are written
to disk, including equipped-item recovery after a server restart and removal of
dropped items. An in-memory heartbeat test
checks that the autosave counter advances only on its minute pulse. Run these with
`cargo test --locked -j 1 --test telnet_reconnect`. The server also accepts
`--bind 127.0.0.1` for local-only play.

Focused shop tests cover quantity parsing, charisma pricing, item acceptance,
keyword expressions, trade-list loading and errors, and message-template validation. They
also check escaped percent signs, keeper-specific messages, shared-keeper room selection and precedence, and transactions
when invalid messages are discarded.

Command scenarios cover purchases by name and listing number, stock grouping and
sorting, filtered listings, unlimited stock, carrying limits, payment, banking,
and insufficient funds or stock. Sale and valuation scenarios cover trade rules,
numbered items, worthless and unsellable items, depleted wands and staves,
zero-coin transactions, sale limits, and ownership and gold transfers. Other
scenarios exercise shop hours, locations, visibility, alignment and class
restrictions, god-level purchases, keeper special procedures, theft protection,
damage protection, and administrator shop displays, unknown trade types, keeper
status and invalid keeper references, customer flags, current-room lookup,
and number validation.

Loader tests check blank and comment lines, EOF handling, and that an
unterminated world string reports EOF instead of looping indefinitely. An
integration test checks zone blank lines and diagnostics for truncated zone, index,
room record, and description. A separate startup test checks malformed shop
trade lists and their file and shop context. A complete shop-loading test
checks annotated numeric fields and the resulting configuration; product-list
tests cover missing object references and safe handling of invalid runtime
product references, and another loader test covers
the legacy fixed-length shop format.

Numbered-name scenarios also exercise picking up and dropping specific objects,
selecting visible characters, and the player-only selector in room and world
lookups. Equipment scenarios cover class restrictions during wear and restore;
regeneration and inventory-peek scenarios cover other class-dependent behavior.

Future priorities:

- Extend persistence coverage to other corrupt-file cases and additional equipment
  and inventory edge cases.
- Introduce controlled randomness and time for repeatable combat, ticks, and timers.
- Extend bounded local-client tests to additional malformed input, reconnects,
  and multiplayer interactions over Telnet and WebSocket.
- Compare selected behavior with the original CircleMUD; investigate differences
  rather than assuming either implementation is always correct.
- Add parser and world-file validation, property tests, and regression tests for
  real bugs; keep normal tests fast and run longer scenarios separately.
- Use AI to suggest edge cases and help diagnose failures, with expected behavior
  reviewed against game rules and independently observable state.

Nested container crash-save/reload is covered by a regression scenario. The
loader preserves the container-first order used by existing Rust save files.
