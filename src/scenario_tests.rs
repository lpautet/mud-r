//! Small, isolated gameplay scenarios driven through the real command interpreter.
use super::*;
use crate::db::{save_char, store_to_char};
use crate::depot::{CharId, ObjId};
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, Seek, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

static NEXT_FILE: AtomicU64 = AtomicU64::new(0);

struct TempPlayerFile(PathBuf);

impl TempPlayerFile {
    fn new() -> (Self, File) {
        let path = std::env::temp_dir().join(format!(
            "mud-r-scenario-{}-{}",
            std::process::id(),
            NEXT_FILE.fetch_add(1, AtomicOrdering::Relaxed)
        ));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
            .expect("create isolated player file");
        (Self(path), file)
    }
}

impl Drop for TempPlayerFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

struct TestWorld {
    game: Game,
    db: DB,
    chars: CharDepot,
    texts: TextDepot,
    objs: ObjDepot,
    player: CharId,
    descriptor: DescriptorId,
    key: ObjId,
}

fn room(number: RoomVnum, name: &str) -> RoomData {
    RoomData {
        number,
        zone: 0,
        sector_type: SectorType::Inside,
        name: name.into(),
        description: format!("{name} description.\r\n"),
        ex_descriptions: vec![],
        dir_option: std::array::from_fn(|_| None),
        room_flags: RoomFlags::empty(),
        light: 1,
        func: None,
        contents: vec![],
        peoples: vec![],
    }
}

fn exit_to(to_room: RoomRnum) -> RoomDirectionData {
    RoomDirectionData {
        general_description: Rc::from(""),
        keyword: Rc::from(""),
        exit_info: ExitFlags::empty(),
        key: -1,
        to_room,
    }
}

impl TestWorld {
    fn new() -> Self {
        let mut texts = TextDepot::default();
        let mut db = DB::new(&mut texts);
        db.no_specials = true;
        let mut start = room(100, "Start room");
        let mut north = room(101, "North room");
        start.dir_option[0] = Some(exit_to(1));
        north.dir_option[2] = Some(exit_to(0));
        db.world = vec![start, north];
        let mut game = Game {
            mother_desc: None,
            websocket_listener: None,
            descriptors: Depot::default(),
            descriptor_list: vec![],
            last_desc: 0,
            circle_shutdown: false,
            circle_reboot: false,
            max_players: 0,
            mins_since_crashsave: 0,
            config: Config {
                nameserver_is_slow: false,
                track_through_doors: true,
            },
        };
        let descriptor = game.descriptors.push(DescriptorData::default());
        let mut chars = CharDepot::default();
        let mut player = CharData {
            nr: -1,
            ..CharData::default()
        };
        player.player.name = Rc::from("Alice");
        player.player.description = texts.add_text("A test adventurer.".into());
        player.player.time.logon = util::time_now();
        player.set_level(10);
        player.set_pos(Position::Standing);
        player.set_str(15);
        player.aff_abils.dex = 15;
        player.set_max_move(100);
        player.set_move(100);
        player.set_max_hit(100);
        player.set_hit(100);
        player.desc = Some(descriptor);
        let player = chars.push(player);
        game.descriptors.get_mut(descriptor).character = Some(player);
        let mut objs = ObjDepot::default();
        db.char_to_room(&mut chars, &objs, player, 0);
        let mut npc = CharData::default();
        npc.player.name = Rc::from("guard");
        npc.player.short_descr = Rc::from("a guard");
        npc.set_mob_flags_bit(MOB_ISNPC);
        npc.set_pos(Position::Standing);
        let npc = chars.push(npc);
        db.char_to_room(&mut chars, &objs, npc, 0);
        let mut key = ObjData {
            item_number: -1,
            name: Rc::from("brass key"),
            short_description: Rc::from("a brass key"),
            description: Rc::from("A brass key lies here."),
            ..ObjData::default()
        };
        key.obj_flags.type_flag = ItemType::Key;
        key.obj_flags.wear_flags = WearFlags::TAKE;
        key.obj_flags.weight = 1;
        let key = objs.push(key);
        db.obj_to_room(objs.get_mut(key), 0);
        Self {
            game,
            db,
            chars,
            texts,
            objs,
            player,
            descriptor,
            key,
        }
    }

    fn command(&mut self, command: &str) -> String {
        self.game
            .descriptors
            .get_mut(self.descriptor)
            .output
            .clear();
        command_interpreter(
            &mut self.game,
            &mut self.db,
            &mut self.chars,
            &mut self.texts,
            &mut self.objs,
            self.player,
            command,
        );
        String::from_utf8_lossy(&self.game.descriptors.get(self.descriptor).output).into_owned()
    }
}

fn add_player(world: &mut TestWorld, name: &str, room: RoomRnum) -> (CharId, DescriptorId) {
    let descriptor = world.game.descriptors.push(DescriptorData::default());
    let mut player = CharData {
        nr: -1,
        desc: Some(descriptor),
        ..CharData::default()
    };
    player.player.name = Rc::from(name);
    player.set_level(10);
    player.set_pos(Position::Standing);
    player.set_str(15);
    player.aff_abils.dex = 15;
    player.set_max_move(100);
    player.set_move(100);
    let player = world.chars.push(player);
    world.game.descriptors.get_mut(descriptor).character = Some(player);
    world
        .db
        .char_to_room(&mut world.chars, &world.objs, player, room);
    (player, descriptor)
}

#[test]
fn zero_character_selector_finds_player_with_matching_npc_name() {
    let mut world = TestWorld::new();
    let guard = *world.db.world[0]
        .peoples
        .iter()
        .find(|&&id| world.chars.get(id).is_npc())
        .unwrap();
    world.chars.get_mut(guard).player.description = world
        .texts
        .add_text("An NPC guard is standing here.".into());
    world.chars.get_mut(guard).set_max_hit(100);
    world.chars.get_mut(guard).set_hit(100);
    let (player, player_desc) = add_player(&mut world, "Guard", 0);
    world.chars.get_mut(player).player.description = world
        .texts
        .add_text("A player named Guard is standing here.".into());
    world.chars.get_mut(player).set_max_hit(100);
    world.chars.get_mut(player).set_hit(100);
    world.db.character_list.extend([guard, player]);

    let output = world.command("look guard");
    assert!(
        output.contains("An NPC guard is standing here."),
        "{output:?}"
    );
    let output = world.command("whisper 0.guard hello");
    assert!(output.contains("You whisper to Guard"), "{output:?}");
    let received = String::from_utf8_lossy(&world.game.descriptors.get(player_desc).output);
    assert!(received.contains("hello"), "{received:?}");

    world
        .db
        .char_from_room(&world.objs, world.chars.get_mut(player));
    world
        .db
        .char_to_room(&mut world.chars, &world.objs, player, 1);
    let mut name = String::from("0.guard");
    let found = crate::handler::get_char_vis(
        &world.game.descriptors,
        &world.chars,
        &world.db,
        world.chars.get(world.player),
        &mut name,
        None,
        crate::handler::FindFlags::CHAR_WORLD,
    );
    assert_eq!(found.map(|ch| ch.id()), Some(player));
}

#[test]
fn numbered_character_names_select_the_matching_visible_person() {
    let mut world = TestWorld::new();
    let first = *world.db.world[0]
        .peoples
        .iter()
        .find(|&&id| world.chars.get(id).is_npc())
        .unwrap();
    world.chars.get_mut(first).player.description =
        world.texts.add_text("The first guard wears blue.".into());
    world.chars.get_mut(first).set_max_hit(100);
    world.chars.get_mut(first).set_hit(100);
    let mut second = CharData::default();
    second.player.name = Rc::from("guard");
    second.player.short_descr = Rc::from("another guard");
    second.player.description = world.texts.add_text("The second guard wears red.".into());
    second.set_mob_flags_bit(MOB_ISNPC);
    second.set_pos(Position::Standing);
    second.set_max_hit(100);
    second.set_hit(100);
    let second = world.chars.push(second);
    world
        .db
        .char_to_room(&mut world.chars, &world.objs, second, 0);

    let output = world.command("look guard");
    assert!(output.contains("The first guard wears blue."), "{output:?}");
    assert!(
        !output.contains("The second guard wears red."),
        "{output:?}"
    );
    let output = world.command("look 2.guard");
    assert!(output.contains("The second guard wears red."), "{output:?}");
    assert!(
        !output.contains("The first guard wears blue."),
        "{output:?}"
    );
    world
        .chars
        .get_mut(first)
        .set_aff_flags_bits(AffectFlags::INVISIBLE);
    let output = world.command("look guard");
    assert!(output.contains("The second guard wears red."), "{output:?}");
    let output = world.command("look 2.guard");
    assert!(
        !output.contains("The first guard wears blue.")
            && !output.contains("The second guard wears red."),
        "{output:?}"
    );
}

#[test]
fn thief_can_peek_at_another_players_inventory_when_looking() {
    for (class, can_peek) in [(Class::Thief, true), (Class::Warrior, false)] {
        let mut world = TestWorld::new();
        let (bob, _) = add_player(&mut world, "Bob", 0);
        world.chars.get_mut(bob).player.description = world.texts.add_text("Bob is here.".into());
        world.chars.get_mut(world.player).set_class(class);
        world.chars.get_mut(world.player).set_level(21);
        world.db.obj_from_room(world.objs.get_mut(world.key));
        world.objs.get_mut(world.key).set_in_room(NOWHERE);
        crate::handler::obj_to_char(world.objs.get_mut(world.key), world.chars.get_mut(bob));

        let output = world.command("look bob");
        assert_eq!(output.contains("attempt to peek"), can_peek, "{output:?}");
        assert_eq!(output.contains("a brass key"), can_peek, "{output:?}");
        assert_eq!(world.objs.get(world.key).carried_by, Some(bob));
        assert!(world.chars.get(world.player).carrying.is_empty());
    }
}

#[test]
fn combat_messages_load_comments_types_and_variants() {
    let mut world = TestWorld::new();
    let (_temp, mut file) = TempPlayerFile::new();
    writeln!(file, "* initial comment\n\n* another comment").unwrap();
    for (attack, label) in [(5, "first"), (6, "second"), (5, "third")] {
        writeln!(file, "M\n{attack}").unwrap();
        for field in 0..12 {
            writeln!(file, "{label} {field}").unwrap();
        }
        writeln!(file, "\n* between records").unwrap();
    }
    file.rewind().unwrap();
    world.db.load_messages_from(BufReader::new(file));

    let first = world
        .db
        .fight_messages
        .iter()
        .find(|list| list.a_type == 5)
        .expect("attack 5");
    assert_eq!(first.messages.len(), 2);
    assert_eq!(first.messages[0].die_msg.attacker_msg.as_ref(), "first 0\n");
    assert_eq!(first.messages[1].hit_msg.attacker_msg.as_ref(), "third 6\n");
    let second = world
        .db
        .fight_messages
        .iter()
        .find(|list| list.a_type == 6)
        .expect("attack 6");
    assert_eq!(second.messages.len(), 1);
    assert_eq!(second.messages[0].god_msg.room_msg.as_ref(), "second 11\n");
    let guard = *world.db.world[0]
        .peoples
        .iter()
        .find(|&&id| world.chars.get(id).is_npc())
        .unwrap();
    let result = crate::fight::skill_message(
        &mut world.game.descriptors,
        &world.chars,
        &world.db,
        &world.objs,
        1,
        world.chars.get(world.player),
        world.chars.get(guard),
        6,
    );
    assert_eq!(result, 1);
    let output = String::from_utf8_lossy(&world.game.descriptors.get(world.descriptor).output);
    assert!(output.contains("second 6"), "{output:?}");

    for (roll, expected) in [(1, "first 6"), (2, "third 6")] {
        world
            .game
            .descriptors
            .get_mut(world.descriptor)
            .output
            .clear();
        let result = crate::fight::with_message_roll(roll, || {
            crate::fight::skill_message(
                &mut world.game.descriptors,
                &world.chars,
                &world.db,
                &world.objs,
                1,
                world.chars.get(world.player),
                world.chars.get(guard),
                5,
            )
        });
        assert_eq!(result, 1);
        let output = String::from_utf8_lossy(&world.game.descriptors.get(world.descriptor).output);
        assert!(output.contains(expected), "{output:?}");
    }
}

#[test]
fn bundled_combat_messages_load_multiple_attack_types() {
    let mut world = TestWorld::new();
    let file = File::open("lib/misc/messages").expect("open bundled combat messages");
    world.db.load_messages_from(BufReader::new(file));

    assert!(world.db.fight_messages.len() > 10);
    assert!(world
        .db
        .fight_messages
        .iter()
        .all(|list| !list.messages.is_empty()));
    assert!(world
        .db
        .fight_messages
        .iter()
        .any(|list| list.a_type == crate::spells::SKILL_BASH));
}

#[test]
fn hitting_a_guard_starts_combat_for_both_characters() {
    let mut world = TestWorld::new();
    let guard = *world.db.world[0]
        .peoples
        .iter()
        .find(|&&id| world.chars.get(id).is_npc())
        .expect("guard in the starting room");
    world.chars.get_mut(guard).set_max_hit(1_000);
    world.chars.get_mut(guard).set_hit(1_000);

    world.command("hit guard");

    assert_eq!(world.chars.get(world.player).fighting_id(), Some(guard));
    assert_eq!(world.chars.get(guard).fighting_id(), Some(world.player));
    assert_eq!(world.chars.get(world.player).get_pos(), Position::Fighting);
    assert_eq!(world.chars.get(guard).get_pos(), Position::Fighting);
    assert!(world.chars.get(guard).get_hit() > 0);
    let health_after_attack = world.chars.get(guard).get_hit();
    let output = world.command("hit guard");
    assert!(output.contains("You do the best you can!"), "{output:?}");
    assert_eq!(world.chars.get(guard).get_hit(), health_after_attack);
    assert_eq!(
        world
            .db
            .combat_list
            .iter()
            .filter(|&&id| id == world.player)
            .count(),
        1
    );
    assert_eq!(
        world
            .db
            .combat_list
            .iter()
            .filter(|&&id| id == guard)
            .count(),
        1
    );
}

#[test]
fn assist_joins_an_allys_fight() {
    let mut world = TestWorld::new();
    let (bob, _) = add_player(&mut world, "Bob", 0);
    let guard = *world.db.world[0]
        .peoples
        .iter()
        .find(|&&id| world.chars.get(id).is_npc())
        .unwrap();
    world.chars.get_mut(guard).set_max_hit(1_000);
    world.chars.get_mut(guard).set_hit(1_000);
    world
        .game
        .set_fighting(&mut world.chars, &mut world.db, &mut world.objs, bob, guard);
    world
        .game
        .set_fighting(&mut world.chars, &mut world.db, &mut world.objs, guard, bob);

    let output = world.command("assist Bob");

    assert!(output.contains("You join the fight!"), "{output:?}");
    assert_eq!(world.chars.get(world.player).fighting_id(), Some(guard));
    assert_eq!(world.chars.get(bob).fighting_id(), Some(guard));
    assert_eq!(world.chars.get(guard).fighting_id(), Some(bob));
}

#[test]
fn assist_reports_when_nobody_is_fighting_the_ally() {
    let mut world = TestWorld::new();
    let (bob, _) = add_player(&mut world, "Bob", 0);

    let output = world.command("assist Bob");

    assert!(output.contains("But nobody is fighting"), "{output:?}");
    assert_eq!(world.chars.get(world.player).fighting_id(), None);
    assert_eq!(world.chars.get(bob).fighting_id(), None);
    assert!(world.db.combat_list.is_empty());
}

#[test]
fn assist_finds_an_attacker_when_the_ally_is_not_fighting_back() {
    let mut world = TestWorld::new();
    let (bob, _) = add_player(&mut world, "Bob", 0);
    let guard = *world.db.world[0]
        .peoples
        .iter()
        .find(|&&id| world.chars.get(id).is_npc())
        .unwrap();
    world.chars.get_mut(guard).set_max_hit(1_000);
    world.chars.get_mut(guard).set_hit(1_000);
    world
        .game
        .set_fighting(&mut world.chars, &mut world.db, &mut world.objs, guard, bob);

    let output = world.command("assist Bob");

    assert!(output.contains("You join the fight!"), "{output:?}");
    assert_eq!(world.chars.get(world.player).fighting_id(), Some(guard));
    assert_eq!(world.chars.get(bob).fighting_id(), None);
    assert_eq!(world.chars.get(guard).fighting_id(), Some(bob));
}

#[test]
fn assist_rejects_an_invisible_opponent() {
    let mut world = TestWorld::new();
    let (bob, _) = add_player(&mut world, "Bob", 0);
    let guard = *world.db.world[0]
        .peoples
        .iter()
        .find(|&&id| world.chars.get(id).is_npc())
        .unwrap();
    world
        .chars
        .get_mut(guard)
        .set_aff_flags_bits(AffectFlags::INVISIBLE);
    world
        .game
        .set_fighting(&mut world.chars, &mut world.db, &mut world.objs, bob, guard);

    let output = world.command("assist Bob");

    assert!(
        output.contains("You can't see who is fighting"),
        "{output:?}"
    );
    assert_eq!(world.chars.get(world.player).fighting_id(), None);
    assert_eq!(world.chars.get(bob).fighting_id(), Some(guard));
    assert_eq!(world.db.combat_list, vec![bob]);
}

#[test]
fn assist_does_not_attack_another_player() {
    let mut world = TestWorld::new();
    let (bob, _) = add_player(&mut world, "Bob", 0);
    let (carol, _) = add_player(&mut world, "Carol", 0);
    world.chars.get_mut(carol).set_max_hit(100);
    world.chars.get_mut(carol).set_hit(100);
    world
        .game
        .set_fighting(&mut world.chars, &mut world.db, &mut world.objs, bob, carol);

    let output = world.command("assist Bob");

    assert!(output.contains("Use 'murder'"), "{output:?}");
    assert_eq!(world.chars.get(world.player).fighting_id(), None);
    assert_eq!(world.chars.get(carol).get_hit(), 100);
    assert_eq!(world.chars.get(carol).fighting_id(), None);
    assert_eq!(world.chars.get(bob).fighting_id(), Some(carol));
    assert_eq!(world.db.combat_list, vec![bob]);
}

#[test]
fn hit_does_not_attack_another_player_without_murder() {
    let mut world = TestWorld::new();
    let (bob, _) = add_player(&mut world, "Bob", 0);
    world.chars.get_mut(bob).set_max_hit(100);
    world.chars.get_mut(bob).set_hit(100);

    let output = world.command("hit Bob");

    assert!(output.contains("Use 'murder'"), "{output:?}");
    assert_eq!(world.chars.get(bob).get_hit(), 100);
    assert_eq!(world.chars.get(world.player).fighting_id(), None);
    assert_eq!(world.chars.get(bob).fighting_id(), None);
    assert!(world.db.combat_list.is_empty());
}

#[test]
fn bashing_a_resistant_guard_fails_and_starts_combat() {
    let mut world = TestWorld::new();
    let guard = *world.db.world[0]
        .peoples
        .iter()
        .find(|&&id| world.chars.get(id).is_npc())
        .expect("guard in the starting room");
    world.chars.get_mut(guard).set_max_hit(1_000);
    world.chars.get_mut(guard).set_hit(1_000);
    world.chars.get_mut(guard).set_mob_flags_bit(MOB_NOBASH);
    world
        .chars
        .get_mut(world.player)
        .set_skill(crate::spells::SKILL_BASH, 100);
    let mut weapon = ObjData::default();
    weapon.set_in_room(NOWHERE);
    weapon.set_obj_type(ItemType::Weapon);
    let weapon = world.objs.push(weapon);
    crate::handler::equip_char(
        &mut world.game.descriptors,
        &mut world.chars,
        &mut world.db,
        &mut world.objs,
        world.player,
        weapon,
        WEAR_WIELD,
    );
    assert_eq!(
        world.chars.get(world.player).get_eq(WEAR_WIELD),
        Some(weapon)
    );

    world.command("bash guard");

    assert_eq!(world.chars.get(guard).get_hit(), 1_000);
    assert_eq!(world.chars.get(world.player).get_pos(), Position::Sitting);
    assert_eq!(world.chars.get(guard).get_pos(), Position::Fighting);
    assert_eq!(world.chars.get(world.player).fighting_id(), Some(guard));
    assert_eq!(world.chars.get(guard).fighting_id(), Some(world.player));
    assert_eq!(
        world.chars.get(world.player).get_wait_state(),
        (PULSE_VIOLENCE * 2) as i32
    );
    assert_eq!(world.db.combat_list.len(), 2);
}

#[test]
fn serious_wounds_stop_the_victim_fighting() {
    for (damage, expected_hit, expected_position) in [
        (1, 0, Position::Stunned),
        (4, -3, Position::Incapacitated),
        (7, -6, Position::MortallyWounded),
    ] {
        let mut world = TestWorld::new();
        let guard = *world.db.world[0]
            .peoples
            .iter()
            .find(|&&id| world.chars.get(id).is_npc())
            .expect("guard in the starting room");
        world.chars.get_mut(guard).set_max_hit(100);
        world.chars.get_mut(guard).set_hit(1);
        world.game.set_fighting(
            &mut world.chars,
            &mut world.db,
            &mut world.objs,
            world.player,
            guard,
        );
        world.game.set_fighting(
            &mut world.chars,
            &mut world.db,
            &mut world.objs,
            guard,
            world.player,
        );

        let result = world.game.damage(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
            world.player,
            guard,
            damage,
            crate::spells::SKILL_BASH,
        );

        assert_eq!(result, damage);
        assert_eq!(world.chars.get(guard).get_hit(), expected_hit);
        assert_eq!(world.chars.get(guard).get_pos(), expected_position);
        assert_eq!(world.chars.get(guard).fighting_id(), None);
        assert_eq!(world.chars.get(world.player).fighting_id(), Some(guard));
        assert_eq!(world.db.combat_list, vec![world.player]);
    }
}

#[test]
fn lethal_damage_creates_a_lootable_corpse_and_cleans_up_combat() {
    let mut world = TestWorld::new();
    let guard = *world.db.world[0]
        .peoples
        .iter()
        .find(|&&id| world.chars.get(id).is_npc())
        .expect("guard in the starting room");
    world.chars.get_mut(guard).nr = -1;
    world.chars.get_mut(guard).set_max_hit(100);
    world.chars.get_mut(guard).set_hit(1);
    world.db.character_list.extend([world.player, guard]);
    world.db.obj_from_room(world.objs.get_mut(world.key));
    crate::handler::obj_to_char(world.objs.get_mut(world.key), world.chars.get_mut(guard));
    world.game.set_fighting(
        &mut world.chars,
        &mut world.db,
        &mut world.objs,
        world.player,
        guard,
    );
    world.game.set_fighting(
        &mut world.chars,
        &mut world.db,
        &mut world.objs,
        guard,
        world.player,
    );

    let result = world.game.damage(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
        world.player,
        guard,
        12,
        crate::spells::SKILL_BASH,
    );

    assert_eq!(result, -1);
    assert!(world.chars.get(guard).mob_flagged(MOB_NOTDEADYET));
    let corpse = *world.db.world[0]
        .contents
        .iter()
        .find(|&&id| world.objs.get(id).short_description.as_ref() == "the corpse of a guard")
        .expect("guard's corpse in the room");
    assert_eq!(world.objs.get(corpse).get_obj_type(), ItemType::Container);
    assert!(world.objs.get(corpse).contains.contains(&world.key));
    assert_eq!(world.objs.get(world.key).in_obj, Some(corpse));
    assert_eq!(world.objs.get(world.key).carried_by, None);

    world.game.extract_pending_chars(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
    );
    assert!(!world.db.world[0].peoples.contains(&guard));
    assert!(!world.db.character_list.contains(&guard));
    assert_eq!(world.chars.get(world.player).fighting_id(), None);
    assert!(world.db.combat_list.is_empty());

    world.command("get key corpse");
    assert!(world.chars.get(world.player).carrying.contains(&world.key));
    assert_eq!(world.objs.get(world.key).carried_by, Some(world.player));
    assert_eq!(world.objs.get(world.key).in_obj, None);
}

#[test]
fn class_restricted_equipment_zaps_only_the_restricted_class() {
    for (flag, restricted, allowed) in [
        (
            ExtraFlags::ANTI_MAGIC_USER,
            Class::MagicUser,
            Class::Warrior,
        ),
        (ExtraFlags::ANTI_CLERIC, Class::Cleric, Class::Warrior),
        (ExtraFlags::ANTI_THIEF, Class::Thief, Class::Warrior),
        (ExtraFlags::ANTI_WARRIOR, Class::Warrior, Class::MagicUser),
    ] {
        for (class, denied) in [(restricted, true), (allowed, false)] {
            let mut world = TestWorld::new();
            world.chars.get_mut(world.player).set_class(class);
            let mut robe = ObjData {
                name: Rc::from("test robe"),
                short_description: Rc::from("a test robe"),
                ..ObjData::default()
            };
            robe.set_in_room(NOWHERE);
            robe.set_obj_wear(WearFlags::TAKE | WearFlags::BODY);
            robe.set_obj_extra_bit(flag);
            robe.set_obj_weight(2);
            let robe = world.objs.push(robe);
            crate::handler::obj_to_char(
                world.objs.get_mut(robe),
                world.chars.get_mut(world.player),
            );

            let output = world.command("wear robe");
            assert_eq!(
                output.contains("You are zapped"),
                denied,
                "{flag:?}: {output:?}"
            );
            if denied {
                assert_eq!(world.chars.get(world.player).get_eq(WEAR_BODY), None);
                assert_eq!(world.objs.get(robe).carried_by, Some(world.player));
                assert_eq!(world.objs.get(robe).worn_by, None);
            } else {
                assert_eq!(world.chars.get(world.player).get_eq(WEAR_BODY), Some(robe));
                assert_eq!(world.objs.get(robe).carried_by, None);
                assert_eq!(world.objs.get(robe).worn_by, Some(world.player));
            }
        }
    }
}

#[test]
fn equipped_weapon_moves_to_the_corpse_and_can_be_looted() {
    let mut world = TestWorld::new();
    let guard = *world.db.world[0]
        .peoples
        .iter()
        .find(|&&id| world.chars.get(id).is_npc())
        .expect("guard in the starting room");
    world.chars.get_mut(guard).nr = -1;
    world.chars.get_mut(guard).set_weight(75);
    world.chars.get_mut(guard).set_max_hit(100);
    world.chars.get_mut(guard).set_hit(1);
    world.db.character_list.extend([world.player, guard]);
    let mut sword = ObjData {
        name: Rc::from("sword"),
        short_description: Rc::from("a sword"),
        ..ObjData::default()
    };
    sword.set_in_room(NOWHERE);
    sword.set_obj_type(ItemType::Weapon);
    sword.set_obj_wear(WearFlags::TAKE | WearFlags::WIELD);
    sword.set_obj_weight(4);
    let sword = world.objs.push(sword);
    crate::handler::equip_char(
        &mut world.game.descriptors,
        &mut world.chars,
        &mut world.db,
        &mut world.objs,
        guard,
        sword,
        WEAR_WIELD,
    );
    assert_eq!(world.chars.get(guard).get_eq(WEAR_WIELD), Some(sword));

    let result = world.game.damage(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
        world.player,
        guard,
        12,
        crate::spells::SKILL_BASH,
    );
    assert_eq!(result, -1);
    let corpse = *world.db.world[0]
        .contents
        .iter()
        .find(|&&id| world.objs.get(id).short_description.as_ref() == "the corpse of a guard")
        .expect("guard's corpse in the room");
    assert_eq!(world.chars.get(guard).get_eq(WEAR_WIELD), None);
    assert_eq!(world.objs.get(sword).worn_by, None);
    assert_eq!(world.objs.get(sword).in_obj, Some(corpse));
    assert!(world.objs.get(corpse).contains.contains(&sword));
    assert_eq!(world.objs.get(sword).get_obj_weight(), 4);
    assert_eq!(world.objs.get(corpse).get_obj_weight(), 79);

    world.game.extract_pending_chars(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
    );
    world.command("get sword corpse");
    assert!(world.chars.get(world.player).carrying.contains(&sword));
    assert_eq!(world.objs.get(sword).carried_by, Some(world.player));
    assert_eq!(world.objs.get(sword).in_obj, None);
    assert_eq!(world.objs.get(corpse).get_obj_weight(), 75);
}

#[test]
fn nested_container_weight_tracks_items_added_and_removed() {
    let mut world = TestWorld::new();
    let mut bag = ObjData::default();
    bag.set_in_room(NOWHERE);
    bag.set_obj_type(ItemType::Container);
    bag.set_obj_weight(5);
    let bag = world.objs.push(bag);
    let mut pouch = ObjData::default();
    pouch.set_in_room(NOWHERE);
    pouch.set_obj_type(ItemType::Container);
    pouch.set_obj_weight(3);
    let pouch = world.objs.push(pouch);
    world.db.obj_from_room(world.objs.get_mut(world.key));
    world.objs.get_mut(world.key).set_in_room(NOWHERE);
    crate::handler::obj_to_char(world.objs.get_mut(bag), world.chars.get_mut(world.player));
    crate::handler::obj_to_obj(&mut world.chars, &mut world.objs, pouch, bag);
    assert_eq!(world.objs.get(bag).get_obj_weight(), 8);
    assert_eq!(world.chars.get(world.player).is_carrying_w(), 8);

    crate::handler::obj_to_obj(&mut world.chars, &mut world.objs, world.key, pouch);

    assert_eq!(world.objs.get(world.key).get_obj_weight(), 1);
    assert_eq!(world.objs.get(pouch).get_obj_weight(), 4);
    assert_eq!(world.objs.get(bag).get_obj_weight(), 9);
    assert_eq!(world.chars.get(world.player).is_carrying_w(), 9);
    assert_eq!(world.objs.get(world.key).in_obj, Some(pouch));

    crate::handler::obj_from_obj(&mut world.chars, &mut world.objs, world.key);
    assert_eq!(world.objs.get(pouch).get_obj_weight(), 3);
    assert_eq!(world.objs.get(bag).get_obj_weight(), 8);
    assert_eq!(world.chars.get(world.player).is_carrying_w(), 8);
    assert_eq!(world.objs.get(world.key).in_obj, None);
}

#[test]
fn moving_loaded_containers_preserves_weights_and_contents() {
    let mut world = TestWorld::new();
    let mut bag = ObjData {
        name: Rc::from("canvas bag"),
        short_description: Rc::from("a canvas bag"),
        ..ObjData::default()
    };
    bag.set_obj_type(ItemType::Container);
    bag.set_obj_wear(WearFlags::TAKE);
    bag.set_obj_weight(5);
    bag.set_obj_val(0, 30);
    let bag = world.objs.push(bag);
    world.db.obj_to_room(world.objs.get_mut(bag), 0);
    let mut pouch = ObjData {
        name: Rc::from("leather pouch"),
        short_description: Rc::from("a leather pouch"),
        ..ObjData::default()
    };
    pouch.set_obj_type(ItemType::Container);
    pouch.set_obj_wear(WearFlags::TAKE);
    pouch.set_obj_weight(3);
    pouch.set_obj_val(0, 20);
    let pouch = world.objs.push(pouch);
    world.db.obj_to_room(world.objs.get_mut(pouch), 0);

    for command in [
        "get bag",
        "get pouch",
        "get key",
        "put key pouch",
        "put pouch bag",
    ] {
        world.command(command);
    }
    assert_eq!(world.objs.get(pouch).get_obj_weight(), 4);
    assert_eq!(world.objs.get(bag).get_obj_weight(), 9);
    assert_eq!(world.chars.get(world.player).is_carrying_w(), 9);
    assert_eq!(world.objs.get(world.key).in_obj, Some(pouch));
    assert_eq!(world.objs.get(pouch).in_obj, Some(bag));

    world.command("drop bag");
    assert_eq!(world.chars.get(world.player).is_carrying_w(), 0);
    assert_eq!(world.objs.get(bag).get_obj_weight(), 9);
    world.command("get bag");
    assert_eq!(world.chars.get(world.player).is_carrying_w(), 9);
    world.command("get pouch bag");
    assert_eq!(world.objs.get(bag).get_obj_weight(), 5);
    assert_eq!(world.objs.get(pouch).get_obj_weight(), 4);
    assert_eq!(world.chars.get(world.player).is_carrying_w(), 9);
    world.command("get key pouch");
    assert_eq!(world.objs.get(pouch).get_obj_weight(), 3);
    assert_eq!(world.objs.get(world.key).get_obj_weight(), 1);
    assert_eq!(world.chars.get(world.player).is_carrying_w(), 9);
    assert!(world.chars.get(world.player).carrying.contains(&world.key));
    assert_eq!(world.objs.get(world.key).in_obj, None);
}

#[test]
fn giving_a_loaded_container_transfers_its_contents_and_weight() {
    let mut world = TestWorld::new();
    let (bob, _) = add_player(&mut world, "Bob", 0);
    let mut bag = ObjData {
        name: Rc::from("canvas bag"),
        short_description: Rc::from("a canvas bag"),
        ..ObjData::default()
    };
    bag.set_obj_type(ItemType::Container);
    bag.set_obj_wear(WearFlags::TAKE);
    bag.set_obj_weight(5);
    bag.set_obj_val(0, 30);
    let bag = world.objs.push(bag);
    world.db.obj_to_room(world.objs.get_mut(bag), 0);
    let mut pouch = ObjData {
        name: Rc::from("leather pouch"),
        short_description: Rc::from("a leather pouch"),
        ..ObjData::default()
    };
    pouch.set_obj_type(ItemType::Container);
    pouch.set_obj_wear(WearFlags::TAKE);
    pouch.set_obj_weight(3);
    pouch.set_obj_val(0, 20);
    let pouch = world.objs.push(pouch);
    world.db.obj_to_room(world.objs.get_mut(pouch), 0);
    for command in [
        "get bag",
        "get pouch",
        "get key",
        "put key pouch",
        "put pouch bag",
    ] {
        world.command(command);
    }
    assert_eq!(world.chars.get(world.player).is_carrying_w(), 9);

    let output = world.command("give bag Bob");

    assert!(output.contains("You give a canvas bag"), "{output:?}");
    assert_eq!(world.chars.get(world.player).is_carrying_w(), 0);
    assert_eq!(world.chars.get(bob).is_carrying_w(), 9);
    assert_eq!(world.objs.get(bag).carried_by, Some(bob));
    assert_eq!(world.objs.get(pouch).in_obj, Some(bag));
    assert_eq!(world.objs.get(world.key).in_obj, Some(pouch));
    assert_eq!(world.objs.get(bag).get_obj_weight(), 9);
    assert_eq!(world.objs.get(pouch).get_obj_weight(), 4);

    for command in ["get pouch bag", "get key pouch"] {
        command_interpreter(
            &mut world.game,
            &mut world.db,
            &mut world.chars,
            &mut world.texts,
            &mut world.objs,
            bob,
            command,
        );
    }
    assert!(world.chars.get(bob).carrying.contains(&world.key));
    assert_eq!(world.objs.get(world.key).carried_by, Some(bob));
    assert_eq!(world.objs.get(world.key).in_obj, None);
    assert_eq!(world.chars.get(bob).is_carrying_w(), 9);
    assert_eq!(world.objs.get(bag).get_obj_weight(), 5);
    assert_eq!(world.objs.get(pouch).get_obj_weight(), 3);
}

#[test]
fn changing_container_owner_updates_all_nested_objects() {
    let mut world = TestWorld::new();
    let mut pouch = ObjData::default();
    pouch.contains.push(world.key);
    let pouch = world.objs.push(pouch);
    let mut bag = ObjData::default();
    bag.contains.push(pouch);
    let bag = world.objs.push(bag);
    for id in [bag, pouch, world.key] {
        world.objs.get_mut(id).carried_by = Some(world.player);
    }

    crate::handler::object_list_new_owner(&mut world.objs, bag, None);

    for id in [bag, pouch, world.key] {
        assert_eq!(world.objs.get(id).carried_by, None);
    }
}

fn rescue_world() -> (TestWorld, CharId, CharId) {
    let mut world = TestWorld::new();
    let (bob, _) = add_player(&mut world, "Bob", 0);
    world.chars.get_mut(bob).set_max_hit(100);
    world.chars.get_mut(bob).set_hit(100);
    world
        .chars
        .get_mut(world.player)
        .set_skill(crate::spells::SKILL_RESCUE, 50);
    let guard = *world.db.world[0]
        .peoples
        .iter()
        .find(|&&id| world.chars.get(id).is_npc())
        .expect("guard in the starting room");
    world.chars.get_mut(guard).set_max_hit(100);
    world.chars.get_mut(guard).set_hit(100);
    (world, bob, guard)
}

#[test]
fn successful_rescue_redirects_the_attacker() {
    let (mut world, bob, guard) = rescue_world();
    world
        .game
        .set_fighting(&mut world.chars, &mut world.db, &mut world.objs, bob, guard);
    world
        .game
        .set_fighting(&mut world.chars, &mut world.db, &mut world.objs, guard, bob);

    let output = crate::act_offensive::with_rescue_roll(50, || world.command("rescue Bob"));

    assert!(output.contains("Banzai!  To the rescue"), "{output:?}");
    assert_eq!(world.chars.get(bob).fighting_id(), None);
    assert_eq!(world.chars.get(bob).get_pos(), Position::Standing);
    assert_eq!(
        world.chars.get(bob).get_wait_state(),
        (2 * PULSE_VIOLENCE) as i32
    );
    assert_eq!(world.chars.get(world.player).fighting_id(), Some(guard));
    assert_eq!(world.chars.get(guard).fighting_id(), Some(world.player));
    assert_eq!(world.chars.get(world.player).get_pos(), Position::Fighting);
    assert_eq!(world.chars.get(guard).get_pos(), Position::Fighting);
    assert_eq!(world.db.combat_list.len(), 2);
    assert!(world.db.combat_list.contains(&world.player));
    assert!(world.db.combat_list.contains(&guard));
}

#[test]
fn rescue_redirects_one_attacker_when_ally_has_two() {
    let (mut world, bob, guard) = rescue_world();
    let mut raider = CharData::default();
    raider.player.name = Rc::from("raider");
    raider.player.short_descr = Rc::from("a raider");
    raider.set_mob_flags_bit(MOB_ISNPC);
    raider.set_pos(Position::Standing);
    raider.set_max_hit(100);
    raider.set_hit(100);
    let raider = world.chars.push(raider);
    world
        .db
        .char_to_room(&mut world.chars, &world.objs, raider, 0);
    world.game.set_fighting(
        &mut world.chars,
        &mut world.db,
        &mut world.objs,
        bob,
        raider,
    );
    world
        .game
        .set_fighting(&mut world.chars, &mut world.db, &mut world.objs, guard, bob);
    world.game.set_fighting(
        &mut world.chars,
        &mut world.db,
        &mut world.objs,
        raider,
        bob,
    );

    let output = crate::act_offensive::with_rescue_roll(50, || world.command("rescue Bob"));

    assert!(output.contains("Banzai!  To the rescue"), "{output:?}");
    assert_eq!(world.chars.get(world.player).fighting_id(), Some(guard));
    assert_eq!(world.chars.get(guard).fighting_id(), Some(world.player));
    assert_eq!(world.chars.get(bob).fighting_id(), Some(raider));
    assert_eq!(world.chars.get(raider).fighting_id(), Some(bob));
    assert_eq!(world.chars.get(bob).get_pos(), Position::Fighting);
    assert_eq!(
        world.chars.get(bob).get_wait_state(),
        (2 * PULSE_VIOLENCE) as i32
    );
    assert_eq!(world.db.combat_list.len(), 4);
    for id in [world.player, bob, guard, raider] {
        assert_eq!(
            world
                .db
                .combat_list
                .iter()
                .filter(|&&fighter| fighter == id)
                .count(),
            1
        );
    }
}

#[test]
fn rescuing_while_fighting_changes_only_the_rescuers_target() {
    let (mut world, bob, guard) = rescue_world();
    let mut raider = CharData::default();
    raider.player.name = Rc::from("raider");
    raider.player.short_descr = Rc::from("a raider");
    raider.set_mob_flags_bit(MOB_ISNPC);
    raider.set_pos(Position::Standing);
    raider.set_max_hit(100);
    raider.set_hit(100);
    let raider = world.chars.push(raider);
    world
        .db
        .char_to_room(&mut world.chars, &world.objs, raider, 0);
    for (fighter, opponent) in [
        (world.player, raider),
        (raider, world.player),
        (bob, guard),
        (guard, bob),
    ] {
        world.game.set_fighting(
            &mut world.chars,
            &mut world.db,
            &mut world.objs,
            fighter,
            opponent,
        );
    }

    let output = crate::act_offensive::with_rescue_roll(50, || world.command("rescue Bob"));

    assert!(output.contains("Banzai!  To the rescue"), "{output:?}");
    assert_eq!(world.chars.get(world.player).fighting_id(), Some(guard));
    assert_eq!(world.chars.get(guard).fighting_id(), Some(world.player));
    assert_eq!(world.chars.get(raider).fighting_id(), Some(world.player));
    assert_eq!(world.chars.get(bob).fighting_id(), None);
    assert_eq!(world.chars.get(bob).get_pos(), Position::Standing);
    assert_eq!(
        world.chars.get(bob).get_wait_state(),
        (2 * PULSE_VIOLENCE) as i32
    );
    assert_eq!(world.db.combat_list.len(), 3);
    for id in [world.player, guard, raider] {
        assert_eq!(
            world
                .db
                .combat_list
                .iter()
                .filter(|&&fighter| fighter == id)
                .count(),
            1
        );
    }
    assert!(!world.db.combat_list.contains(&bob));
}

#[test]
fn failed_rescue_preserves_combat_targets() {
    let (mut world, bob, guard) = rescue_world();
    world
        .game
        .set_fighting(&mut world.chars, &mut world.db, &mut world.objs, bob, guard);
    world
        .game
        .set_fighting(&mut world.chars, &mut world.db, &mut world.objs, guard, bob);
    let combat_before = world.db.combat_list.clone();
    let output = crate::act_offensive::with_rescue_roll(51, || world.command("rescue Bob"));

    assert!(output.contains("You fail the rescue!"), "{output:?}");
    assert_eq!(world.chars.get(bob).fighting_id(), Some(guard));
    assert_eq!(world.chars.get(guard).fighting_id(), Some(bob));
    assert_eq!(world.chars.get(world.player).fighting_id(), None);
    assert_eq!(world.chars.get(bob).get_wait_state(), 0);
    assert_eq!(world.db.combat_list, combat_before);
}

#[test]
fn rescue_roll_of_101_fails_at_maximum_skill() {
    let (mut world, bob, guard) = rescue_world();
    world
        .chars
        .get_mut(world.player)
        .set_skill(crate::spells::SKILL_RESCUE, 100);
    world
        .game
        .set_fighting(&mut world.chars, &mut world.db, &mut world.objs, bob, guard);
    world
        .game
        .set_fighting(&mut world.chars, &mut world.db, &mut world.objs, guard, bob);
    let combat_before = world.db.combat_list.clone();

    let output = crate::act_offensive::with_rescue_roll(101, || world.command("rescue Bob"));

    assert!(output.contains("You fail the rescue!"), "{output:?}");
    assert_eq!(world.chars.get(world.player).fighting_id(), None);
    assert_eq!(world.chars.get(bob).fighting_id(), Some(guard));
    assert_eq!(world.chars.get(guard).fighting_id(), Some(bob));
    assert_eq!(world.chars.get(bob).get_wait_state(), 0);
    assert_eq!(world.db.combat_list, combat_before);
}

#[test]
fn rescue_reports_when_ally_has_no_attacker() {
    let (mut world, bob, guard) = rescue_world();
    let output = world.command("rescue Bob");

    assert!(output.contains("But nobody is fighting"), "{output:?}");
    assert_eq!(world.chars.get(bob).fighting_id(), None);
    assert_eq!(world.chars.get(guard).fighting_id(), None);
    assert_eq!(world.chars.get(world.player).fighting_id(), None);
    assert_eq!(world.chars.get(bob).get_wait_state(), 0);
    assert!(world.db.combat_list.is_empty());
}

#[test]
fn rescue_rejects_the_character_the_player_is_attacking() {
    let (mut world, _, guard) = rescue_world();
    world.game.set_fighting(
        &mut world.chars,
        &mut world.db,
        &mut world.objs,
        world.player,
        guard,
    );
    world.game.set_fighting(
        &mut world.chars,
        &mut world.db,
        &mut world.objs,
        guard,
        world.player,
    );
    let combat_before = world.db.combat_list.clone();
    let player_health = world.chars.get(world.player).get_hit();
    let guard_health = world.chars.get(guard).get_hit();

    let output = world.command("rescue guard");

    assert!(
        output.contains("How can you rescue someone you are trying to kill?"),
        "{output:?}"
    );
    assert_eq!(world.chars.get(world.player).fighting_id(), Some(guard));
    assert_eq!(world.chars.get(guard).fighting_id(), Some(world.player));
    assert_eq!(world.chars.get(world.player).get_pos(), Position::Fighting);
    assert_eq!(world.chars.get(guard).get_pos(), Position::Fighting);
    assert_eq!(world.chars.get(world.player).get_hit(), player_health);
    assert_eq!(world.chars.get(guard).get_hit(), guard_health);
    assert_eq!(world.chars.get(guard).get_wait_state(), 0);
    assert_eq!(world.db.combat_list, combat_before);
}

#[test]
fn direct_player_damage_marks_killer_and_does_not_hurt_victim() {
    let (mut world, bob, guard) = rescue_world();
    world.game.set_fighting(
        &mut world.chars,
        &mut world.db,
        &mut world.objs,
        world.player,
        guard,
    );
    world
        .game
        .set_fighting(&mut world.chars, &mut world.db, &mut world.objs, bob, guard);
    assert!(!world.chars.get(world.player).plr_flagged(PLR_KILLER));

    let damage = world.game.damage(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
        world.player,
        bob,
        10,
        crate::spells::SKILL_BASH,
    );

    assert!(world.chars.get(world.player).plr_flagged(PLR_KILLER));
    assert_eq!(damage, 0);
    assert_eq!(world.chars.get(bob).get_hit(), 100);
    assert_eq!(world.chars.get(world.player).fighting_id(), Some(guard));
    assert_eq!(world.chars.get(bob).fighting_id(), Some(guard));
}

#[test]
fn killer_flag_blocks_damage_to_others_but_not_to_self() {
    let (mut world, _, guard) = rescue_world();
    world
        .chars
        .get_mut(world.player)
        .set_plr_flag_bit(PLR_KILLER);
    let damage_to_guard = world.game.damage(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
        world.player,
        guard,
        10,
        crate::spells::SKILL_BASH,
    );
    assert_eq!(damage_to_guard, 0);
    assert_eq!(world.chars.get(guard).get_hit(), 100);

    let self_damage = world.game.damage(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
        world.player,
        world.player,
        10,
        crate::spells::SKILL_BASH,
    );
    assert_eq!(self_damage, 10);
    assert_eq!(world.chars.get(world.player).get_hit(), 90);
}

#[test]
fn hit_does_not_attack_characters_in_other_rooms() {
    for situation in 0..3 {
        let mut world = TestWorld::new();
        let guard = *world.db.world[0]
            .peoples
            .iter()
            .find(|&&id| world.chars.get(id).is_npc())
            .expect("guard in the starting room");
        world.chars.get_mut(guard).set_max_hit(100);
        world.chars.get_mut(guard).set_hit(100);
        let other_target = if situation == 2 {
            let (bob, _) = add_player(&mut world, "Bob", 0);
            Some(bob)
        } else {
            None
        };
        let initial_target = if situation == 1 {
            Some(guard)
        } else {
            other_target
        };
        if let Some(target) = initial_target {
            world.game.set_fighting(
                &mut world.chars,
                &mut world.db,
                &mut world.objs,
                world.player,
                target,
            );
        }
        world
            .db
            .char_from_room(&world.objs, world.chars.get_mut(guard));
        world
            .db
            .char_to_room(&mut world.chars, &world.objs, guard, 1);
        world
            .game
            .descriptors
            .get_mut(world.descriptor)
            .output
            .clear();

        world.game.hit(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
            world.player,
            guard,
            crate::spells::TYPE_UNDEFINED,
        );

        assert_eq!(
            world.chars.get(guard).get_hit(),
            100,
            "situation {situation}"
        );
        assert_eq!(
            world.chars.get(guard).fighting_id(),
            None,
            "situation {situation}"
        );
        assert_eq!(world.chars.get(guard).get_pos(), Position::Standing);
        assert_eq!(
            world.chars.get(world.player).fighting_id(),
            other_target,
            "situation {situation}"
        );
        assert_eq!(
            world.db.combat_list.contains(&world.player),
            other_target.is_some()
        );
        assert!(!world.db.combat_list.contains(&guard));
        assert!(world
            .game
            .descriptors
            .get(world.descriptor)
            .output
            .is_empty());
    }
}

#[test]
fn lethal_self_damage_creates_one_corpse_and_schedules_extraction() {
    let mut world = TestWorld::new();
    world.chars.get_mut(world.player).set_hit(1);

    let result = world.game.damage(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
        world.player,
        world.player,
        12,
        crate::spells::SKILL_BASH,
    );

    assert_eq!(result, -1);
    assert_eq!(world.chars.get(world.player).get_pos(), Position::Dead);
    assert!(world.chars.get(world.player).plr_flagged(PLR_NOTDEADYET));
    assert_eq!(world.db.extractions_pending, 1);
    let corpses = world.db.world[0]
        .contents
        .iter()
        .filter(|&&id| world.objs.get(id).short_description.as_ref() == "the corpse of Alice")
        .count();
    assert_eq!(corpses, 1);
    assert_eq!(
        world.game.damage(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
            world.player,
            world.player,
            12,
            crate::spells::SKILL_BASH,
        ),
        -1
    );
    assert_eq!(world.db.extractions_pending, 1);
    assert_eq!(
        world.db.world[0]
            .contents
            .iter()
            .filter(|&&id| world.objs.get(id).short_description.as_ref() == "the corpse of Alice")
            .count(),
        1
    );
}

#[test]
fn lethal_damage_to_linkless_player_creates_corpse_and_schedules_extraction() {
    let (mut world, bob, guard) = rescue_world();
    world.chars.get_mut(bob).desc = None;
    world.chars.get_mut(bob).set_hit(1);

    let result = world.game.damage(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
        guard,
        bob,
        12,
        crate::spells::SKILL_BASH,
    );

    assert_eq!(result, -1);
    assert_eq!(world.chars.get(bob).get_pos(), Position::Dead);
    assert!(world.chars.get(bob).plr_flagged(PLR_NOTDEADYET));
    assert_eq!(world.db.extractions_pending, 1);
    assert!(world.db.world[0].contents.iter().any(|&id| world
        .objs
        .get(id)
        .short_description
        .as_ref()
        == "the corpse of Bob"));
}

#[test]
fn npc_experience_changes_once_without_player_leveling_rules() {
    for (initial, change, expected) in [
        (1_000, 150, 1_150),
        (1_000, -30, 970),
        (0, -5, -5),
        (1_000, 0, 1_000),
    ] {
        let mut world = TestWorld::new();
        let guard = *world.db.world[0]
            .peoples
            .iter()
            .find(|&&id| world.chars.get(id).is_npc())
            .expect("guard in the starting room");
        world.chars.get_mut(guard).set_level(10);
        world.chars.get_mut(guard).set_exp(initial);

        crate::limits::gain_exp(
            guard,
            change,
            &mut world.game,
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
        );

        assert_eq!(
            world.chars.get(guard).get_exp(),
            expected,
            "change {change}"
        );
        assert_eq!(world.chars.get(guard).get_level(), 10, "change {change}");
    }
}

#[test]
fn condition_warnings_are_sent_only_when_a_condition_reaches_zero() {
    let mut world = TestWorld::new();
    let condition = crate::structs::FULL;
    world.chars.get_mut(world.player).set_cond(condition, 2);
    crate::limits::gain_condition(
        &mut world.game.descriptors,
        world.chars.get_mut(world.player),
        condition,
        -1,
    );
    assert!(world
        .game
        .descriptors
        .get(world.descriptor)
        .output
        .is_empty());
    crate::limits::gain_condition(
        &mut world.game.descriptors,
        world.chars.get_mut(world.player),
        condition,
        -1,
    );
    let output = String::from_utf8_lossy(&world.game.descriptors.get(world.descriptor).output);
    assert!(output.contains("You are hungry."), "{output:?}");
    assert_eq!(world.chars.get(world.player).get_cond(condition), 0);
}

#[test]
fn player_regeneration_tick_applies_caster_class_modifiers() {
    for position in [Position::Standing, Position::Sleeping] {
        for (class, caster) in [
            (Class::MagicUser, true),
            (Class::Cleric, true),
            (Class::Thief, false),
            (Class::Warrior, false),
        ] {
            let mut world = TestWorld::new();
            world.db.character_list.push(world.player);
            let player = world.chars.get_mut(world.player);
            player.set_pos(position);
            player.set_cond(crate::structs::FULL, 24);
            player.set_cond(crate::structs::THIRST, 24);
            player.set_max_hit(1_000);
            player.set_max_mana(1_000);
            player.set_hit(100);
            player.set_mana(100);
            player.set_class(Class::Warrior);
            let baseline_hit = crate::limits::hit_gain(player);
            let baseline_mana = crate::limits::mana_gain(player);
            assert!(baseline_hit > 0 && baseline_mana > 0);
            player.set_class(class);
            let expected_hit = if caster {
                baseline_hit / 2
            } else {
                baseline_hit
            };
            let expected_mana = if caster {
                baseline_mana * 2
            } else {
                baseline_mana
            };

            world.game.point_update(
                &mut world.chars,
                &mut world.db,
                &mut world.texts,
                &mut world.objs,
            );

            assert_eq!(
                world.chars.get(world.player).get_hit(),
                100 + i16::from(expected_hit)
            );
            assert_eq!(
                world.chars.get(world.player).get_mana(),
                100 + i16::from(expected_mana)
            );
        }
    }
}

#[test]
fn poison_reduces_npc_regeneration() {
    let mut world = TestWorld::new();
    let guard = *world.db.world[0]
        .peoples
        .iter()
        .find(|&&id| world.chars.get(id).is_npc())
        .unwrap();
    world.chars.get_mut(guard).set_level(12);
    let guard = world.chars.get_mut(guard);
    assert_eq!(
        (
            crate::limits::hit_gain(guard),
            crate::limits::mana_gain(guard),
            crate::limits::move_gain(guard)
        ),
        (12, 12, 12)
    );
    guard.set_aff_flags_bits(AffectFlags::POISON);
    assert_eq!(
        (
            crate::limits::hit_gain(guard),
            crate::limits::mana_gain(guard),
            crate::limits::move_gain(guard)
        ),
        (3, 3, 3)
    );
}

#[test]
fn decaying_corpse_drops_its_contents_in_the_room() {
    for carried in [false, true] {
        let mut world = TestWorld::new();
        let mut corpse = ObjData {
            item_number: -1,
            ..ObjData::default()
        };
        corpse.set_in_room(NOWHERE);
        corpse.set_obj_type(ItemType::Container);
        corpse.set_obj_val(3, 1);
        corpse.set_obj_timer(1);
        corpse.set_obj_weight(10);
        let corpse = world.objs.push(corpse);
        world.db.object_list.push(corpse);
        world.db.obj_from_room(world.objs.get_mut(world.key));
        world.objs.get_mut(world.key).set_in_room(NOWHERE);
        crate::handler::obj_to_obj(&mut world.chars, &mut world.objs, world.key, corpse);
        if carried {
            crate::handler::obj_to_char(
                world.objs.get_mut(corpse),
                world.chars.get_mut(world.player),
            );
        } else {
            world.db.obj_to_room(world.objs.get_mut(corpse), 0);
        }

        world.game.point_update(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
        );

        assert!(
            world.db.world[0].contents.contains(&world.key),
            "carried: {carried}"
        );
        assert_eq!(world.objs.get(world.key).in_obj, None);
        assert_eq!(world.objs.get(world.key).in_room(), 0);
        assert!(!world.db.object_list.contains(&corpse));
        assert!(!world.chars.get(world.player).carrying.contains(&corpse));
        assert_eq!(world.chars.get(world.player).is_carrying_w(), 0);
    }
}

#[test]
fn decaying_nested_corpse_preserves_loot_and_container_weights() {
    for carried in [false, true] {
        let mut world = TestWorld::new();
        let mut bag = ObjData {
            item_number: -1,
            ..ObjData::default()
        };
        bag.set_in_room(NOWHERE);
        bag.set_obj_type(ItemType::Container);
        bag.set_obj_weight(5);
        let bag = world.objs.push(bag);
        let mut pouch = ObjData {
            item_number: -1,
            ..ObjData::default()
        };
        pouch.set_in_room(NOWHERE);
        pouch.set_obj_type(ItemType::Container);
        pouch.set_obj_weight(3);
        let pouch = world.objs.push(pouch);
        let mut corpse = ObjData {
            item_number: -1,
            ..ObjData::default()
        };
        corpse.set_in_room(NOWHERE);
        corpse.set_obj_type(ItemType::Container);
        corpse.set_obj_val(3, 1);
        corpse.set_obj_timer(1);
        corpse.set_obj_weight(10);
        let corpse = world.objs.push(corpse);
        world.db.object_list.push(corpse);
        world.db.obj_from_room(world.objs.get_mut(world.key));
        world.objs.get_mut(world.key).set_in_room(NOWHERE);
        for (item, container) in [(world.key, corpse), (corpse, pouch), (pouch, bag)] {
            crate::handler::obj_to_obj(&mut world.chars, &mut world.objs, item, container);
        }
        if carried {
            crate::handler::obj_to_char(world.objs.get_mut(bag), world.chars.get_mut(world.player));
        } else {
            world.db.obj_to_room(world.objs.get_mut(bag), 0);
        }
        assert_eq!(world.objs.get(corpse).get_obj_weight(), 11);
        assert_eq!(world.objs.get(pouch).get_obj_weight(), 14);
        assert_eq!(world.objs.get(bag).get_obj_weight(), 19);

        world.game.point_update(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
        );

        assert!(!world.db.object_list.contains(&corpse));
        assert_eq!(world.objs.get(pouch).contains, vec![world.key]);
        assert_eq!(world.objs.get(world.key).in_obj, Some(pouch));
        assert_eq!(world.objs.get(pouch).in_obj, Some(bag));
        assert_eq!(world.objs.get(world.key).get_obj_weight(), 1);
        assert_eq!(world.objs.get(pouch).get_obj_weight(), 4);
        assert_eq!(world.objs.get(bag).get_obj_weight(), 9);
        assert_eq!(
            world.chars.get(world.player).is_carrying_w(),
            if carried { 9 } else { 0 }
        );
        assert_eq!(
            world.objs.get(bag).carried_by,
            if carried { Some(world.player) } else { None }
        );
        assert_eq!(world.db.world[0].contents.contains(&bag), !carried);
    }
}

#[test]
fn titles_distinguish_default_and_empty_and_fit_the_storage_limit() {
    let mut world = TestWorld::new();
    let player = world.chars.get_mut(world.player);
    player.set_class(Class::Warrior);
    player.set_level(2);
    crate::limits::set_title(player, None);
    assert_eq!(
        player.get_title().as_ref(),
        crate::class::title_male(Class::Warrior, 2)
    );

    crate::limits::set_title(player, Some(""));
    assert_eq!(player.get_title().as_ref(), "");
    let long_ascii = "x".repeat(MAX_TITLE_LENGTH + 1);
    crate::limits::set_title(player, Some(&long_ascii));
    assert_eq!(player.get_title().as_ref(), "x".repeat(MAX_TITLE_LENGTH));
    let multibyte = format!("{}é", "x".repeat(MAX_TITLE_LENGTH - 1));
    crate::limits::set_title(player, Some(&multibyte));
    assert_eq!(
        player.get_title().as_ref(),
        "x".repeat(MAX_TITLE_LENGTH - 1)
    );
    assert!(player.get_title().len() <= MAX_TITLE_LENGTH);
}

#[test]
fn gaining_one_level_updates_the_default_title() {
    let mut world = TestWorld::new();
    let player = world.chars.get_mut(world.player);
    player.set_class(Class::Warrior);
    player.set_level(1);
    player.set_pfilepos(-1);
    player.set_title(Some(Rc::from("old title")));
    player.set_exp(crate::class::level_exp(Class::Warrior, 2) - 1);

    crate::limits::gain_exp(
        world.player,
        1,
        &mut world.game,
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
    );

    assert_eq!(world.chars.get(world.player).get_level(), 2);
    assert_eq!(
        world.chars.get(world.player).get_title().as_ref(),
        crate::class::title_male(Class::Warrior, 2)
    );
}

#[test]
fn ordinary_experience_does_not_change_immortal_experience() {
    let mut world = TestWorld::new();
    world.chars.get_mut(world.player).set_level(LVL_IMMORT);
    world.chars.get_mut(world.player).set_exp(1_000);

    crate::limits::gain_exp(
        world.player,
        100,
        &mut world.game,
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
    );

    assert_eq!(world.chars.get(world.player).get_exp(), 1_000);
}

#[test]
fn aggressive_guard_ignores_ineligible_players_and_attacks_an_eligible_one() {
    let mut world = TestWorld::new();
    let guard = *world.db.world[0]
        .peoples
        .iter()
        .find(|&&id| world.chars.get(id).is_npc())
        .expect("guard in the starting room");
    world.db.mob_protos.push(CharData::default());
    world.db.mob_index.push(IndexData {
        vnum: 1000,
        number: 1,
        func: None,
    });
    let npc = world.chars.get_mut(guard);
    npc.nr = 0;
    npc.set_level(10);
    npc.set_max_hit(1_000);
    npc.set_hit(1_000);
    npc.set_mob_flags_bit(MOB_SENTINEL | MOB_AGGRESSIVE);
    world.db.character_list.push(guard);
    world
        .chars
        .get_mut(world.player)
        .set_prf_flags_bits(PrefFlags::NOHASSLE);
    let (bob, _) = add_player(&mut world, "Bob", 0);
    world.chars.get_mut(bob).set_max_hit(1_000);
    world.chars.get_mut(bob).set_hit(1_000);
    world
        .chars
        .get_mut(bob)
        .set_aff_flags_bits(AffectFlags::INVISIBLE);

    world.game.mobile_activity(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
    );
    assert_eq!(world.chars.get(guard).fighting_id(), None);
    assert!(world.db.combat_list.is_empty());

    let (carol, _) = add_player(&mut world, "Carol", 0);
    world.chars.get_mut(carol).set_max_hit(1_000);
    world.chars.get_mut(carol).set_hit(1_000);
    world.game.mobile_activity(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
    );

    assert_eq!(world.chars.get(guard).in_room(), 0);
    assert_eq!(world.chars.get(guard).fighting_id(), Some(carol));
    assert_eq!(world.chars.get(carol).fighting_id(), Some(guard));
    assert_eq!(world.chars.get(world.player).fighting_id(), None);
    assert_eq!(world.chars.get(bob).fighting_id(), None);
    assert_eq!(world.db.combat_list.len(), 2);
    assert!(world.db.combat_list.contains(&guard));
    assert!(world.db.combat_list.contains(&carol));
    assert_eq!(world.chars.get(bob).get_hit(), 1_000);
}

#[test]
fn memory_guard_recognizes_an_attacker_after_they_leave_and_return() {
    let mut world = TestWorld::new();
    let guard = *world.db.world[0]
        .peoples
        .iter()
        .find(|&&id| world.chars.get(id).is_npc())
        .expect("guard in the starting room");
    world.db.mob_protos.push(CharData::default());
    world.db.mob_index.push(IndexData {
        vnum: 1000,
        number: 1,
        func: None,
    });
    let npc = world.chars.get_mut(guard);
    npc.nr = 0;
    npc.set_level(10);
    npc.set_max_hit(1_000);
    npc.set_hit(1_000);
    npc.set_mob_flags_bit(MOB_SENTINEL | MOB_MEMORY);
    world.db.character_list.push(guard);
    world.chars.get_mut(world.player).set_idnum(42);
    world.chars.get_mut(world.player).set_max_hit(1_000);
    world.chars.get_mut(world.player).set_hit(1_000);
    let (bob, _) = add_player(&mut world, "Bob", 0);
    world.chars.get_mut(bob).set_idnum(43);
    world.chars.get_mut(bob).set_max_hit(1_000);
    world.chars.get_mut(bob).set_hit(1_000);

    world.command("hit guard");
    assert_eq!(world.chars.get(guard).memory(), &vec![42]);
    assert_eq!(world.chars.get(guard).fighting_id(), Some(world.player));
    world
        .db
        .char_from_room(&world.objs, world.chars.get_mut(world.player));
    world
        .db
        .char_to_room(&mut world.chars, &world.objs, world.player, 1);
    world.game.perform_violence(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
    );
    assert!(world.db.combat_list.is_empty());

    world.game.mobile_activity(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
    );
    assert_eq!(world.chars.get(guard).fighting_id(), None);
    assert_eq!(world.chars.get(bob).fighting_id(), None);

    world.command("south");
    assert_eq!(world.chars.get(world.player).in_room(), 0);
    world
        .game
        .descriptors
        .get_mut(world.descriptor)
        .output
        .clear();
    world.game.mobile_activity(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
    );

    assert_eq!(world.chars.get(guard).fighting_id(), Some(world.player));
    assert_eq!(world.chars.get(world.player).fighting_id(), Some(guard));
    assert_eq!(world.chars.get(bob).fighting_id(), None);
    assert_eq!(world.chars.get(bob).get_hit(), 1_000);
    assert_eq!(world.chars.get(guard).memory(), &vec![42]);
    assert_eq!(world.db.combat_list.len(), 2);
    let output = String::from_utf8_lossy(&world.game.descriptors.get(world.descriptor).output);
    assert!(
        output.contains("You're the fiend that attacked me"),
        "{output:?}"
    );
}

#[test]
fn helper_guard_aids_an_npc_fighting_a_player_unless_blind_or_charmed() {
    for restriction in [None, Some(AffectFlags::BLIND), Some(AffectFlags::CHARM)] {
        let mut world = TestWorld::new();
        let guard = *world.db.world[0]
            .peoples
            .iter()
            .find(|&&id| world.chars.get(id).is_npc())
            .expect("guard in the starting room");
        world.db.mob_protos.push(CharData::default());
        world.db.mob_index.push(IndexData {
            vnum: 1000,
            number: 1,
            func: None,
        });
        let helper = world.chars.get_mut(guard);
        helper.nr = 0;
        helper.set_level(10);
        helper.set_max_hit(1_000);
        helper.set_hit(1_000);
        helper.set_mob_flags_bit(MOB_SENTINEL | MOB_HELPER);
        if let Some(flag) = restriction {
            helper.set_aff_flags_bits(flag);
        }
        world.db.character_list.push(guard);
        world.chars.get_mut(world.player).set_max_hit(1_000);
        world.chars.get_mut(world.player).set_hit(1_000);
        let mut ally = CharData::default();
        ally.player.name = Rc::from("soldier");
        ally.player.short_descr = Rc::from("a soldier");
        ally.set_mob_flags_bit(MOB_ISNPC);
        ally.set_pos(Position::Standing);
        ally.set_max_hit(1_000);
        ally.set_hit(1_000);
        let ally = world.chars.push(ally);
        world
            .db
            .char_to_room(&mut world.chars, &world.objs, ally, 0);
        world.game.set_fighting(
            &mut world.chars,
            &mut world.db,
            &mut world.objs,
            world.player,
            ally,
        );
        world.game.set_fighting(
            &mut world.chars,
            &mut world.db,
            &mut world.objs,
            ally,
            world.player,
        );
        world
            .game
            .descriptors
            .get_mut(world.descriptor)
            .output
            .clear();

        world.game.mobile_activity(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
        );

        assert_eq!(world.chars.get(world.player).fighting_id(), Some(ally));
        assert_eq!(world.chars.get(ally).fighting_id(), Some(world.player));
        assert_eq!(
            world.chars.get(guard).fighting_id(),
            if restriction.is_none() {
                Some(world.player)
            } else {
                None
            }
        );
        assert_eq!(
            world.db.combat_list.len(),
            if restriction.is_none() { 3 } else { 2 }
        );
        let output = String::from_utf8_lossy(&world.game.descriptors.get(world.descriptor).output);
        assert_eq!(
            output.contains("jumps to the aid of"),
            restriction.is_none(),
            "{output:?}"
        );
    }
}

#[test]
fn wimpy_aggressive_guard_attacks_sleeping_but_not_awake_player() {
    let mut world = TestWorld::new();
    let guard = *world.db.world[0]
        .peoples
        .iter()
        .find(|&&id| world.chars.get(id).is_npc())
        .expect("guard in the starting room");
    world.db.mob_protos.push(CharData::default());
    world.db.mob_index.push(IndexData {
        vnum: 1000,
        number: 1,
        func: None,
    });
    let npc = world.chars.get_mut(guard);
    npc.nr = 0;
    npc.set_level(10);
    npc.set_max_hit(1_000);
    npc.set_hit(1_000);
    npc.set_mob_flags_bit(MOB_SENTINEL | MOB_AGGRESSIVE | MOB_WIMPY);
    world.db.character_list.push(guard);
    world.chars.get_mut(world.player).set_max_hit(1_000);
    world.chars.get_mut(world.player).set_hit(1_000);

    world.game.mobile_activity(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
    );
    assert_eq!(world.chars.get(guard).fighting_id(), None);
    assert_eq!(world.chars.get(world.player).get_hit(), 1_000);
    assert!(world.db.combat_list.is_empty());

    world
        .chars
        .get_mut(world.player)
        .set_pos(Position::Sleeping);
    world.game.mobile_activity(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
    );
    assert_eq!(world.chars.get(guard).fighting_id(), Some(world.player));
    assert_eq!(world.chars.get(world.player).fighting_id(), Some(guard));
    assert!(world.chars.get(world.player).get_hit() < 1_000);
    assert_eq!(world.db.combat_list.len(), 2);
}

#[test]
fn alignment_aggressive_guards_only_attack_matching_players() {
    for (flag, alignments) in [
        (
            MOB_AGGR_EVIL,
            [true, true, false, false, false, false, false],
        ),
        (
            MOB_AGGR_NEUTRAL,
            [false, false, true, true, true, false, false],
        ),
        (
            MOB_AGGR_GOOD,
            [false, false, false, false, false, true, true],
        ),
    ] {
        for (alignment, expected_attack) in [-351, -350, -349, 0, 349, 350, 351]
            .into_iter()
            .zip(alignments)
        {
            let mut world = TestWorld::new();
            let guard = *world.db.world[0]
                .peoples
                .iter()
                .find(|&&id| world.chars.get(id).is_npc())
                .expect("guard in the starting room");
            world.db.mob_protos.push(CharData::default());
            world.db.mob_index.push(IndexData {
                vnum: 1000,
                number: 1,
                func: None,
            });
            let npc = world.chars.get_mut(guard);
            npc.nr = 0;
            npc.set_level(10);
            npc.set_max_hit(1_000);
            npc.set_hit(1_000);
            npc.set_mob_flags_bit(MOB_SENTINEL | flag);
            world.db.character_list.push(guard);
            world.chars.get_mut(world.player).set_alignment(alignment);
            world.chars.get_mut(world.player).set_max_hit(1_000);
            world.chars.get_mut(world.player).set_hit(1_000);

            world.game.mobile_activity(
                &mut world.chars,
                &mut world.db,
                &mut world.texts,
                &mut world.objs,
            );

            assert_eq!(
                world.chars.get(guard).fighting_id(),
                if expected_attack {
                    Some(world.player)
                } else {
                    None
                },
                "flag {flag}, alignment {alignment}"
            );
            assert_eq!(
                world.chars.get(world.player).fighting_id(),
                if expected_attack { Some(guard) } else { None },
                "flag {flag}, alignment {alignment}"
            );
            assert_eq!(
                world.db.combat_list.len(),
                if expected_attack { 2 } else { 0 }
            );
            if !expected_attack {
                assert_eq!(world.chars.get(world.player).get_hit(), 1_000);
            }
        }
    }
}

#[test]
fn memory_guard_waits_until_remembered_player_is_visible_and_unprotected() {
    for invisible in [true, false] {
        let mut world = TestWorld::new();
        let guard = *world.db.world[0]
            .peoples
            .iter()
            .find(|&&id| world.chars.get(id).is_npc())
            .expect("guard in the starting room");
        world.db.mob_protos.push(CharData::default());
        world.db.mob_index.push(IndexData {
            vnum: 1000,
            number: 1,
            func: None,
        });
        let npc = world.chars.get_mut(guard);
        npc.nr = 0;
        npc.set_level(10);
        npc.set_max_hit(1_000);
        npc.set_hit(1_000);
        npc.set_mob_flags_bit(MOB_SENTINEL | MOB_MEMORY);
        world.db.character_list.push(guard);
        world.chars.get_mut(world.player).set_idnum(42);
        world.chars.get_mut(world.player).set_max_hit(1_000);
        world.chars.get_mut(world.player).set_hit(1_000);
        crate::mobact::remember(&mut world.chars, guard, world.player);
        if invisible {
            world
                .chars
                .get_mut(world.player)
                .set_aff_flags_bits(AffectFlags::INVISIBLE);
        } else {
            world
                .chars
                .get_mut(world.player)
                .set_prf_flags_bits(PrefFlags::NOHASSLE);
        }

        world.game.mobile_activity(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
        );
        assert_eq!(world.chars.get(guard).fighting_id(), None);
        assert_eq!(world.chars.get(world.player).fighting_id(), None);
        assert_eq!(world.chars.get(world.player).get_hit(), 1_000);
        assert_eq!(world.chars.get(guard).memory(), &vec![42]);
        assert!(world.db.combat_list.is_empty());

        if invisible {
            world
                .chars
                .get_mut(world.player)
                .remove_aff_flags(AffectFlags::INVISIBLE);
        } else {
            world
                .chars
                .get_mut(world.player)
                .remove_prf_flags_bits(PrefFlags::NOHASSLE);
        }
        world.game.mobile_activity(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
        );
        assert_eq!(world.chars.get(guard).fighting_id(), Some(world.player));
        assert_eq!(world.chars.get(world.player).fighting_id(), Some(guard));
        assert_eq!(world.chars.get(guard).memory(), &vec![42]);
        assert_eq!(world.db.combat_list.len(), 2);
    }
}

#[test]
fn npc_memory_deduplicates_and_forgets_only_the_selected_player() {
    let mut world = TestWorld::new();
    let guard = *world.db.world[0]
        .peoples
        .iter()
        .find(|&&id| world.chars.get(id).is_npc())
        .expect("guard in the starting room");
    world.db.mob_protos.push(CharData::default());
    world.db.mob_index.push(IndexData {
        vnum: 1000,
        number: 1,
        func: None,
    });
    let npc = world.chars.get_mut(guard);
    npc.nr = 0;
    npc.set_level(10);
    npc.set_max_hit(1_000);
    npc.set_hit(1_000);
    npc.set_mob_flags_bit(MOB_SENTINEL | MOB_MEMORY);
    world.db.character_list.push(guard);
    world.chars.get_mut(world.player).set_idnum(42);
    let (bob, _) = add_player(&mut world, "Bob", 0);
    world.chars.get_mut(bob).set_idnum(43);
    world.chars.get_mut(bob).set_max_hit(1_000);
    world.chars.get_mut(bob).set_hit(1_000);
    let (carol, _) = add_player(&mut world, "Carol", 0);
    world.chars.get_mut(carol).set_idnum(44);

    crate::mobact::remember(&mut world.chars, guard, world.player);
    crate::mobact::remember(&mut world.chars, guard, world.player);
    crate::mobact::remember(&mut world.chars, guard, bob);
    assert_eq!(world.chars.get(guard).memory(), &vec![42, 43]);
    crate::mobact::forget(&mut world.chars, guard, carol);
    assert_eq!(world.chars.get(guard).memory(), &vec![42, 43]);
    crate::mobact::forget(&mut world.chars, guard, world.player);
    assert_eq!(world.chars.get(guard).memory(), &vec![43]);

    world.game.mobile_activity(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
    );
    assert_eq!(world.chars.get(guard).fighting_id(), Some(bob));
    assert_eq!(world.chars.get(bob).fighting_id(), Some(guard));
    assert_eq!(world.chars.get(world.player).fighting_id(), None);
    assert_eq!(world.chars.get(carol).fighting_id(), None);
    world.chars.get_mut(guard).clear_memory();
    assert!(world.chars.get(guard).memory().is_empty());
}

#[test]
fn memory_guard_remembers_a_new_attacker_when_it_starts_fighting_them() {
    let mut world = TestWorld::new();
    let guard = *world.db.world[0]
        .peoples
        .iter()
        .find(|&&id| world.chars.get(id).is_npc())
        .expect("guard in the starting room");
    world.chars.get_mut(guard).set_mob_flags_bit(MOB_MEMORY);
    world.chars.get_mut(guard).set_max_hit(1_000);
    world.chars.get_mut(guard).set_hit(1_000);
    world.chars.get_mut(world.player).set_idnum(42);
    let (bob, _) = add_player(&mut world, "Bob", 0);
    world.chars.get_mut(bob).set_idnum(43);
    world.chars.get_mut(bob).set_max_hit(1_000);
    world.chars.get_mut(bob).set_hit(1_000);

    world.command("hit guard");
    assert_eq!(world.chars.get(guard).memory(), &vec![42]);
    command_interpreter(
        &mut world.game,
        &mut world.db,
        &mut world.chars,
        &mut world.texts,
        &mut world.objs,
        bob,
        "hit guard",
    );
    assert_eq!(world.chars.get(guard).fighting_id(), Some(world.player));
    assert_eq!(world.chars.get(bob).fighting_id(), Some(guard));
    assert_eq!(world.chars.get(guard).memory(), &vec![42]);

    world.db.stop_fighting(world.chars.get_mut(guard));
    let damage = world.game.damage(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
        bob,
        guard,
        0,
        crate::spells::SKILL_BASH,
    );
    assert_eq!(damage, 0);
    assert_eq!(world.chars.get(guard).fighting_id(), Some(bob));
    assert_eq!(world.chars.get(guard).memory(), &vec![42, 43]);
}

#[test]
fn charmed_aggressive_guard_obeys_or_attacks_based_on_control_roll() {
    for (rolls, restrained, charmed, snarls) in [
        (&[20, 1][..], true, true, false),
        (&[20, 0][..], true, true, true),
        (&[2, 1][..], true, true, false),
        (&[1][..], false, true, false),
        (&[][..], false, false, false),
    ] {
        let mut world = TestWorld::new();
        let guard = *world.db.world[0]
            .peoples
            .iter()
            .find(|&&id| world.chars.get(id).is_npc())
            .expect("guard in the starting room");
        world.db.mob_protos.push(CharData::default());
        world.db.mob_index.push(IndexData {
            vnum: 1000,
            number: 1,
            func: None,
        });
        let npc = world.chars.get_mut(guard);
        npc.nr = 0;
        npc.set_level(10);
        npc.set_int(5);
        npc.set_max_hit(1_000);
        npc.set_hit(1_000);
        npc.set_mob_flags_bit(MOB_SENTINEL | MOB_AGGRESSIVE);
        world.db.character_list.push(guard);
        world.chars.get_mut(world.player).set_cha(18);
        world
            .chars
            .get_mut(world.player)
            .set_prf_flags_bits(PrefFlags::NOHASSLE);
        crate::util::add_follower(
            &mut world.game.descriptors,
            &mut world.chars,
            &mut world.db,
            guard,
            world.player,
        );
        if charmed {
            world
                .chars
                .get_mut(guard)
                .set_aff_flags_bits(AffectFlags::CHARM);
        }
        let guard_desc = world.game.descriptors.push(DescriptorData::default());
        world.game.descriptors.get_mut(guard_desc).character = Some(guard);
        world.chars.get_mut(guard).desc = Some(guard_desc);
        let (bob, _) = add_player(&mut world, "Bob", 0);
        world.chars.get_mut(bob).set_max_hit(1_000);
        world.chars.get_mut(bob).set_hit(1_000);

        crate::mobact::with_control_rolls(rolls, || {
            world.game.mobile_activity(
                &mut world.chars,
                &mut world.db,
                &mut world.texts,
                &mut world.objs,
            );
        });

        assert_eq!(
            world.chars.get(guard).fighting_id(),
            if restrained { None } else { Some(bob) },
            "rolls {rolls:?}"
        );
        assert_eq!(
            world.chars.get(bob).fighting_id(),
            if restrained { None } else { Some(guard) },
            "rolls {rolls:?}"
        );
        assert_eq!(world.chars.get(guard).master, Some(world.player));
        assert_eq!(
            world.chars.get(guard).aff_flagged(AffectFlags::CHARM),
            charmed
        );
        let output = String::from_utf8_lossy(&world.game.descriptors.get(guard_desc).output);
        assert_eq!(
            output.contains("That action is not supported."),
            snarls,
            "rolls {rolls:?}: {output:?}"
        );
        assert_eq!(world.db.combat_list.len(), if restrained { 0 } else { 2 });
        if restrained {
            assert_eq!(world.chars.get(bob).get_hit(), 1_000);
        }
    }
}

#[test]
fn rebelling_charmed_guard_stops_following_even_if_master_is_protected() {
    for protected in [false, true] {
        let mut world = TestWorld::new();
        let guard = *world.db.world[0]
            .peoples
            .iter()
            .find(|&&id| world.chars.get(id).is_npc())
            .expect("guard in the starting room");
        world.db.mob_protos.push(CharData::default());
        world.db.mob_index.push(IndexData {
            vnum: 1000,
            number: 1,
            func: None,
        });
        let npc = world.chars.get_mut(guard);
        npc.nr = 0;
        npc.set_level(10);
        npc.set_max_hit(1_000);
        npc.set_hit(1_000);
        npc.set_mob_flags_bit(MOB_SENTINEL);
        world.db.character_list.push(guard);
        let master = world.chars.get_mut(world.player);
        master.set_cha(2);
        master.set_max_hit(1_000);
        master.set_hit(1_000);
        if protected {
            master.set_prf_flags_bits(PrefFlags::NOHASSLE);
        }
        crate::util::add_follower(
            &mut world.game.descriptors,
            &mut world.chars,
            &mut world.db,
            guard,
            world.player,
        );
        world
            .chars
            .get_mut(guard)
            .set_aff_flags_bits(AffectFlags::CHARM);
        let mut other = CharData::default();
        other.player.name = Rc::from("other");
        other.player.short_descr = Rc::from("another follower");
        other.set_mob_flags_bit(MOB_ISNPC);
        other.set_pos(Position::Standing);
        let other = world.chars.push(other);
        world
            .db
            .char_to_room(&mut world.chars, &world.objs, other, 0);
        crate::util::add_follower(
            &mut world.game.descriptors,
            &mut world.chars,
            &mut world.db,
            other,
            world.player,
        );

        crate::mobact::with_control_rolls(&[1], || {
            world.game.mobile_activity(
                &mut world.chars,
                &mut world.db,
                &mut world.texts,
                &mut world.objs,
            );
        });

        assert_eq!(
            world.chars.get(guard).master,
            None,
            "protected: {protected}"
        );
        assert!(!world.chars.get(guard).aff_flagged(AffectFlags::CHARM));
        assert!(!world
            .chars
            .get(world.player)
            .followers
            .iter()
            .any(|f| f.follower == guard));
        assert_eq!(world.chars.get(other).master, Some(world.player));
        assert!(world
            .chars
            .get(world.player)
            .followers
            .iter()
            .any(|f| f.follower == other));
        assert_eq!(
            world.chars.get(guard).fighting_id(),
            if protected { None } else { Some(world.player) }
        );
        assert_eq!(
            world.chars.get(world.player).fighting_id(),
            if protected { None } else { Some(guard) }
        );
        if protected {
            assert_eq!(world.chars.get(world.player).get_hit(), 1_000);
        }
    }
}

fn setup_mobile_for_activity(world: &mut TestWorld, flags: i64) -> CharId {
    let guard = *world.db.world[0]
        .peoples
        .iter()
        .find(|&&id| world.chars.get(id).is_npc())
        .expect("guard in the starting room");
    world.db.mob_protos.push(CharData::default());
    world.db.mob_index.push(IndexData {
        vnum: 1000,
        number: 1,
        func: None,
    });
    let npc = world.chars.get_mut(guard);
    npc.nr = 0;
    npc.set_level(10);
    npc.set_str(15);
    npc.set_max_hit(1_000);
    npc.set_hit(1_000);
    npc.set_mob_flags_bit(flags);
    world.db.character_list.push(guard);
    guard
}

#[test]
fn mobile_movement_respects_room_exit_zone_and_position_restrictions() {
    for (case, expected_room) in [
        ("open", 1),
        ("sentinel", 0),
        ("no_mob", 0),
        ("death", 0),
        ("stay_zone_other", 0),
        ("stay_zone_same", 1),
        ("closed", 0),
        ("resting", 0),
        ("no_direction", 0),
        ("no_exit", 0),
        ("other_zone_allowed", 1),
    ] {
        let mut world = TestWorld::new();
        let flags = match case {
            "sentinel" => MOB_SENTINEL,
            "stay_zone_other" | "stay_zone_same" => MOB_STAY_ZONE,
            _ => 0,
        };
        let guard = setup_mobile_for_activity(&mut world, flags);
        match case {
            "no_mob" => world.db.world[1].room_flags.insert(RoomFlags::NOMOB),
            "death" => world.db.world[1].room_flags.insert(RoomFlags::DEATH),
            "stay_zone_other" | "other_zone_allowed" => world.db.world[1].zone = 1,
            "closed" => world.db.world[0].dir_option[0]
                .as_mut()
                .unwrap()
                .exit_info
                .insert(ExitFlags::CLOSED),
            "resting" => world.chars.get_mut(guard).set_pos(Position::Resting),
            "no_exit" => world.db.world[0].dir_option[0] = None,
            _ => {}
        }
        let direction_roll = if case == "no_direction" { 6 } else { 0 };
        crate::mobact::with_activity_rolls(&[direction_roll], || {
            world.game.mobile_activity(
                &mut world.chars,
                &mut world.db,
                &mut world.texts,
                &mut world.objs,
            );
        });
        assert_eq!(world.chars.get(guard).in_room(), expected_room, "{case}");
        assert_eq!(
            world.db.world[0].peoples.contains(&guard),
            expected_room == 0,
            "{case}"
        );
        assert_eq!(
            world.db.world[1].peoples.contains(&guard),
            expected_room == 1,
            "{case}"
        );
    }
}

#[test]
fn scavenger_picks_the_most_valuable_eligible_object_on_a_successful_roll() {
    for (roll, should_scavenge) in [(0, true), (1, false)] {
        let mut world = TestWorld::new();
        let guard = setup_mobile_for_activity(&mut world, MOB_SENTINEL | MOB_SCAVENGER);
        world.objs.get_mut(world.key).set_obj_cost(7);
        let mut valuable = ObjData {
            item_number: -1,
            name: Rc::from("valuable coin"),
            short_description: Rc::from("a valuable coin"),
            ..ObjData::default()
        };
        valuable.set_obj_wear(WearFlags::TAKE);
        valuable.set_obj_weight(1);
        valuable.set_obj_cost(20);
        let valuable = world.objs.push(valuable);
        world.db.obj_to_room(world.objs.get_mut(valuable), 0);
        let mut fixed = ObjData {
            item_number: -1,
            name: Rc::from("fixed gem"),
            short_description: Rc::from("a fixed gem"),
            ..ObjData::default()
        };
        fixed.set_obj_cost(100);
        let fixed = world.objs.push(fixed);
        world.db.obj_to_room(world.objs.get_mut(fixed), 0);
        let mut heavy = ObjData {
            item_number: -1,
            name: Rc::from("heavy statue"),
            short_description: Rc::from("a heavy statue"),
            ..ObjData::default()
        };
        heavy.set_obj_wear(WearFlags::TAKE);
        heavy.set_obj_weight(world.chars.get(guard).can_carry_w() as i32 + 1);
        heavy.set_obj_cost(200);
        let heavy = world.objs.push(heavy);
        world.db.obj_to_room(world.objs.get_mut(heavy), 0);

        crate::mobact::with_activity_rolls(&[roll, 18], || {
            world.game.mobile_activity(
                &mut world.chars,
                &mut world.db,
                &mut world.texts,
                &mut world.objs,
            );
        });

        assert_eq!(
            world.chars.get(guard).carrying.contains(&valuable),
            should_scavenge
        );
        assert_eq!(
            world.objs.get(valuable).carried_by,
            if should_scavenge { Some(guard) } else { None }
        );
        assert_eq!(
            world.db.world[0].contents.contains(&valuable),
            !should_scavenge
        );
        for id in [world.key, fixed, heavy] {
            assert!(world.db.world[0].contents.contains(&id));
            assert_eq!(world.objs.get(id).carried_by, None);
        }
        assert_eq!(
            world.chars.get(guard).is_carrying_w(),
            if should_scavenge { 1 } else { 0 }
        );
    }
}

#[test]
fn scavenger_only_selects_invisible_items_when_it_can_see_them() {
    for can_detect in [false, true] {
        let mut world = TestWorld::new();
        let guard = setup_mobile_for_activity(&mut world, MOB_SENTINEL | MOB_SCAVENGER);
        world.objs.get_mut(world.key).set_obj_cost(7);
        let mut gem = ObjData {
            item_number: -1,
            name: Rc::from("hidden gem"),
            short_description: Rc::from("a hidden gem"),
            ..ObjData::default()
        };
        gem.set_obj_wear(WearFlags::TAKE);
        gem.set_obj_weight(1);
        gem.set_obj_cost(20);
        gem.set_obj_extra_bit(ExtraFlags::INVISIBLE);
        let gem = world.objs.push(gem);
        world.db.obj_to_room(world.objs.get_mut(gem), 0);
        if can_detect {
            world
                .chars
                .get_mut(guard)
                .set_aff_flags_bits(AffectFlags::DETECT_INVIS);
        }

        crate::mobact::with_activity_rolls(&[0, 18], || {
            world.game.mobile_activity(
                &mut world.chars,
                &mut world.db,
                &mut world.texts,
                &mut world.objs,
            );
        });

        let chosen = if can_detect { gem } else { world.key };
        let left = if can_detect { world.key } else { gem };
        assert_eq!(world.chars.get(guard).carrying, vec![chosen]);
        assert_eq!(world.objs.get(chosen).carried_by, Some(guard));
        assert!(world.db.world[0].contents.contains(&left));
        assert_eq!(world.objs.get(left).carried_by, None);
    }
}

#[test]
fn scavenger_respects_item_capacity_and_picks_up_after_space_is_freed() {
    let mut world = TestWorld::new();
    let guard = setup_mobile_for_activity(&mut world, MOB_SENTINEL | MOB_SCAVENGER);
    world.objs.get_mut(world.key).set_obj_cost(7);
    let capacity = world.chars.get(guard).can_carry_n() as usize;
    let mut held = Vec::new();
    for _ in 0..capacity {
        let item = world.objs.push(ObjData {
            item_number: -1,
            ..ObjData::default()
        });
        crate::handler::obj_to_char(world.objs.get_mut(item), world.chars.get_mut(guard));
        held.push(item);
    }

    crate::mobact::with_activity_rolls(&[0, 18], || {
        world.game.mobile_activity(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
        );
    });
    assert!(world.db.world[0].contents.contains(&world.key));
    assert_eq!(world.objs.get(world.key).carried_by, None);
    assert_eq!(world.chars.get(guard).is_carrying_n() as usize, capacity);

    crate::handler::obj_from_char(&mut world.chars, world.objs.get_mut(held[0]));
    crate::mobact::with_activity_rolls(&[0, 18], || {
        world.game.mobile_activity(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
        );
    });
    assert_eq!(world.objs.get(world.key).carried_by, Some(guard));
    assert!(!world.db.world[0].contents.contains(&world.key));
    assert_eq!(world.chars.get(guard).is_carrying_n() as usize, capacity);
}

#[test]
fn sleeping_or_fighting_mobile_does_not_wander_scavenge_or_start_a_fight() {
    for fighting in [false, true] {
        let mut world = TestWorld::new();
        let guard = setup_mobile_for_activity(&mut world, MOB_SCAVENGER | MOB_AGGRESSIVE);
        world.objs.get_mut(world.key).set_obj_cost(100);
        if fighting {
            world.game.set_fighting(
                &mut world.chars,
                &mut world.db,
                &mut world.objs,
                guard,
                world.player,
            );
            world.game.set_fighting(
                &mut world.chars,
                &mut world.db,
                &mut world.objs,
                world.player,
                guard,
            );
        } else {
            world.chars.get_mut(guard).set_pos(Position::Sleeping);
        }
        let combat_before = world.db.combat_list.clone();
        let player_health = world.chars.get(world.player).get_hit();

        crate::mobact::with_activity_rolls(&[], || {
            world.game.mobile_activity(
                &mut world.chars,
                &mut world.db,
                &mut world.texts,
                &mut world.objs,
            );
        });

        assert_eq!(world.chars.get(guard).in_room(), 0, "fighting: {fighting}");
        assert_eq!(
            world.chars.get(guard).get_pos(),
            if fighting {
                Position::Fighting
            } else {
                Position::Sleeping
            }
        );
        assert_eq!(
            world.chars.get(guard).fighting_id(),
            if fighting { Some(world.player) } else { None }
        );
        assert_eq!(
            world.chars.get(world.player).fighting_id(),
            if fighting { Some(guard) } else { None }
        );
        assert_eq!(world.chars.get(world.player).get_hit(), player_health);
        assert_eq!(world.db.combat_list, combat_before);
        assert!(world.db.world[0].contents.contains(&world.key));
        assert_eq!(world.objs.get(world.key).carried_by, None);
        assert!(world.chars.get(guard).carrying.is_empty());
    }
}

#[test]
fn scavenger_only_picks_objects_worth_more_than_one() {
    for (cost, should_pick_up) in [(0, false), (1, false), (2, true)] {
        let mut world = TestWorld::new();
        let guard = setup_mobile_for_activity(&mut world, MOB_SENTINEL | MOB_SCAVENGER);
        world.objs.get_mut(world.key).set_obj_cost(cost);
        world
            .game
            .descriptors
            .get_mut(world.descriptor)
            .output
            .clear();

        crate::mobact::with_activity_rolls(&[0, 18], || {
            world.game.mobile_activity(
                &mut world.chars,
                &mut world.db,
                &mut world.texts,
                &mut world.objs,
            );
        });

        assert_eq!(
            world.chars.get(guard).carrying.contains(&world.key),
            should_pick_up,
            "cost {cost}"
        );
        assert_eq!(
            world.db.world[0].contents.contains(&world.key),
            !should_pick_up
        );
        assert_eq!(
            world.objs.get(world.key).carried_by,
            if should_pick_up { Some(guard) } else { None }
        );
        assert_eq!(
            world.chars.get(guard).is_carrying_n(),
            if should_pick_up { 1 } else { 0 }
        );
        let output = String::from_utf8_lossy(&world.game.descriptors.get(world.descriptor).output);
        assert_eq!(
            output.contains("gets a brass key"),
            should_pick_up,
            "cost {cost}: {output:?}"
        );
    }
}

#[test]
fn scavenger_picks_the_most_recent_of_equally_valuable_objects() {
    let mut world = TestWorld::new();
    let guard = setup_mobile_for_activity(&mut world, MOB_SENTINEL | MOB_SCAVENGER);
    world.objs.get_mut(world.key).set_obj_cost(20);
    let mut coin = ObjData {
        item_number: -1,
        name: Rc::from("gold coin"),
        short_description: Rc::from("a gold coin"),
        ..ObjData::default()
    };
    coin.set_obj_wear(WearFlags::TAKE);
    coin.set_obj_weight(1);
    coin.set_obj_cost(20);
    let coin = world.objs.push(coin);
    world.db.obj_to_room(world.objs.get_mut(coin), 0);

    crate::mobact::with_activity_rolls(&[0, 18], || {
        world.game.mobile_activity(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
        );
    });

    assert_eq!(world.objs.get(coin).carried_by, Some(guard));
    assert!(world.chars.get(guard).carrying.contains(&coin));
    assert!(world.db.world[0].contents.contains(&world.key));
    assert_eq!(world.objs.get(world.key).carried_by, None);
}

#[test]
fn charmed_mobile_does_not_wander_away_from_a_present_master() {
    for master_present in [true, false] {
        let mut world = TestWorld::new();
        let guard = setup_mobile_for_activity(&mut world, 0);
        world.chars.get_mut(world.player).set_cha(18);
        crate::util::add_follower(
            &mut world.game.descriptors,
            &mut world.chars,
            &mut world.db,
            guard,
            world.player,
        );
        world
            .chars
            .get_mut(guard)
            .set_aff_flags_bits(AffectFlags::CHARM);
        if !master_present {
            world
                .db
                .char_from_room(&world.objs, world.chars.get_mut(world.player));
            world
                .db
                .char_to_room(&mut world.chars, &world.objs, world.player, 1);
        }
        world
            .game
            .descriptors
            .get_mut(world.descriptor)
            .output
            .clear();

        crate::mobact::with_activity_rolls(&[0], || {
            world.game.mobile_activity(
                &mut world.chars,
                &mut world.db,
                &mut world.texts,
                &mut world.objs,
            );
        });

        assert_eq!(
            world.chars.get(guard).in_room(),
            if master_present { 0 } else { 1 }
        );
        assert_eq!(
            world.chars.get(world.player).in_room(),
            if master_present { 0 } else { 1 }
        );
        assert_eq!(world.chars.get(guard).master, Some(world.player));
        assert!(world.chars.get(guard).aff_flagged(AffectFlags::CHARM));
        assert!(world
            .chars
            .get(world.player)
            .followers
            .iter()
            .any(|f| f.follower == guard));
        assert_eq!(world.db.world[0].peoples.contains(&guard), master_present);
        assert_eq!(world.db.world[1].peoples.contains(&guard), !master_present);
        let output = String::from_utf8_lossy(&world.game.descriptors.get(world.descriptor).output);
        assert_eq!(
            output.contains("bursts into tears"),
            master_present,
            "{output:?}"
        );
    }
}

#[test]
fn scavenger_picks_up_an_item_before_wandering_to_the_next_room() {
    let mut world = TestWorld::new();
    let guard = setup_mobile_for_activity(&mut world, MOB_SCAVENGER);
    world.objs.get_mut(world.key).set_obj_cost(20);
    world
        .game
        .descriptors
        .get_mut(world.descriptor)
        .output
        .clear();

    crate::mobact::with_activity_rolls(&[0, 0], || {
        world.game.mobile_activity(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
        );
    });

    assert_eq!(world.chars.get(guard).in_room(), 1);
    assert!(!world.db.world[0].peoples.contains(&guard));
    assert!(world.db.world[1].peoples.contains(&guard));
    assert!(!world.db.world[0].contents.contains(&world.key));
    assert!(!world.db.world[1].contents.contains(&world.key));
    assert_eq!(world.objs.get(world.key).carried_by, Some(guard));
    assert_eq!(world.objs.get(world.key).in_room(), NOWHERE);
    assert_eq!(world.chars.get(guard).carrying, vec![world.key]);
    assert_eq!(world.chars.get(guard).is_carrying_w(), 1);
    let output = String::from_utf8_lossy(&world.game.descriptors.get(world.descriptor).output);
    let picked_up = output.find("gets a brass key").expect("pickup message");
    let left = output.find("leaves north").expect("departure message");
    assert!(picked_up < left, "{output:?}");
}

#[test]
fn scavenger_collects_destination_item_on_the_next_activity_tick() {
    let mut world = TestWorld::new();
    let guard = setup_mobile_for_activity(&mut world, MOB_SCAVENGER);
    world.objs.get_mut(world.key).set_obj_cost(20);
    world.db.obj_from_room(world.objs.get_mut(world.key));
    world.db.obj_to_room(world.objs.get_mut(world.key), 1);

    crate::mobact::with_activity_rolls(&[0], || {
        world.game.mobile_activity(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
        );
    });
    assert_eq!(world.chars.get(guard).in_room(), 1);
    assert!(world.db.world[1].contents.contains(&world.key));
    assert_eq!(world.objs.get(world.key).carried_by, None);
    assert!(world.chars.get(guard).carrying.is_empty());

    crate::mobact::with_activity_rolls(&[0, 18], || {
        world.game.mobile_activity(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
        );
    });
    assert_eq!(world.chars.get(guard).in_room(), 1);
    assert!(!world.db.world[1].contents.contains(&world.key));
    assert_eq!(world.objs.get(world.key).carried_by, Some(guard));
    assert_eq!(world.chars.get(guard).carrying, vec![world.key]);
    assert_eq!(world.chars.get(guard).is_carrying_w(), 1);
}

#[test]
fn aggressive_mobile_attacks_player_after_entering_their_room() {
    let mut world = TestWorld::new();
    let guard = setup_mobile_for_activity(&mut world, MOB_AGGRESSIVE);
    world.chars.get_mut(world.player).set_max_hit(1_000);
    world.chars.get_mut(world.player).set_hit(1_000);
    world
        .db
        .char_from_room(&world.objs, world.chars.get_mut(world.player));
    world
        .db
        .char_to_room(&mut world.chars, &world.objs, world.player, 1);

    crate::mobact::with_activity_rolls(&[18], || {
        world.game.mobile_activity(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
        );
    });
    assert_eq!(world.chars.get(guard).in_room(), 0);
    assert_eq!(world.chars.get(guard).fighting_id(), None);
    assert_eq!(world.chars.get(world.player).fighting_id(), None);
    assert_eq!(world.chars.get(world.player).get_hit(), 1_000);
    assert!(world.db.combat_list.is_empty());

    crate::mobact::with_activity_rolls(&[0], || {
        world.game.mobile_activity(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
        );
    });
    assert_eq!(world.chars.get(guard).in_room(), 1);
    assert!(!world.db.world[0].peoples.contains(&guard));
    assert!(world.db.world[1].peoples.contains(&guard));
    assert_eq!(world.chars.get(guard).fighting_id(), Some(world.player));
    assert_eq!(world.chars.get(world.player).fighting_id(), Some(guard));
    assert_eq!(world.chars.get(guard).get_pos(), Position::Fighting);
    assert_eq!(world.chars.get(world.player).get_pos(), Position::Fighting);
    assert!(world.chars.get(world.player).get_hit() > 0);
    assert_eq!(world.db.combat_list.len(), 2);
}

#[test]
fn aggressive_mobile_cannot_attack_a_player_in_a_peaceful_destination() {
    let mut world = TestWorld::new();
    let guard = setup_mobile_for_activity(&mut world, MOB_AGGRESSIVE);
    world.chars.get_mut(world.player).set_max_hit(1_000);
    world.chars.get_mut(world.player).set_hit(1_000);
    world.db.world[1].room_flags.insert(RoomFlags::PEACEFUL);
    world
        .db
        .char_from_room(&world.objs, world.chars.get_mut(world.player));
    world
        .db
        .char_to_room(&mut world.chars, &world.objs, world.player, 1);

    crate::mobact::with_activity_rolls(&[0], || {
        world.game.mobile_activity(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
        );
    });
    assert_eq!(world.chars.get(guard).in_room(), 1);
    assert_eq!(world.chars.get(world.player).in_room(), 1);
    assert_eq!(world.chars.get(guard).fighting_id(), None);
    assert_eq!(world.chars.get(world.player).fighting_id(), None);
    assert_eq!(world.chars.get(world.player).get_hit(), 1_000);
    assert_eq!(world.chars.get(guard).get_hit(), 1_000);
    assert!(world.db.combat_list.is_empty());

    crate::mobact::with_activity_rolls(&[18], || {
        world.game.mobile_activity(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
        );
    });
    assert_eq!(world.chars.get(guard).in_room(), 1);
    assert_eq!(world.chars.get(guard).fighting_id(), None);
    assert_eq!(world.chars.get(world.player).fighting_id(), None);
    assert_eq!(world.chars.get(world.player).get_hit(), 1_000);
    assert!(world.db.combat_list.is_empty());
}

fn shop_world_with_two_swords() -> (TestWorld, CharId, Vec<ObjId>) {
    let mut world = TestWorld::new();
    let keeper = setup_mobile_for_activity(&mut world, 0);
    world.db.no_specials = false;
    world.db.character_list.push(world.player);
    world.chars.get_mut(world.player).set_cha(15);
    world.chars.get_mut(world.player).set_gold(500);
    world.chars.get_mut(keeper).set_cha(15);
    world.chars.get_mut(keeper).set_gold(100);
    world.db.shop_index.push(crate::shops::ShopData {
        vnum: 1,
        producing: vec![],
        profit_buy: 1.0,
        profit_sell: 0.5,
        type_: vec![],
        no_such_item1: Rc::from("%s no such item"),
        no_such_item2: Rc::from("%s no such item"),
        missing_cash1: Rc::from("%s no cash"),
        missing_cash2: Rc::from("%s no cash"),
        do_not_buy: Rc::from("%s not buying"),
        message_buy: Rc::from("%s That will be %d coins."),
        message_sell: Rc::from("%s You get %d coins."),
        temper1: 0,
        bitvector: 0,
        keeper: 0,
        with_who: 0,
        in_room: vec![100],
        open1: 0,
        close1: 23,
        open2: 0,
        close2: 23,
        bank_account: 0,
        lastsort: 0,
        func: None,
    });
    crate::shops::assign_the_shopkeepers(&mut world.db);
    let mut stock = Vec::new();
    for _ in 0..2 {
        let mut sword = ObjData {
            item_number: -1,
            name: Rc::from("training sword"),
            short_description: Rc::from("a training sword"),
            ..ObjData::default()
        };
        sword.set_in_room(NOWHERE);
        sword.set_obj_type(ItemType::Weapon);
        sword.set_obj_wear(WearFlags::TAKE);
        sword.set_obj_weight(1);
        sword.set_obj_cost(70);
        let sword = world.objs.push(sword);
        crate::handler::obj_to_char(world.objs.get_mut(sword), world.chars.get_mut(keeper));
        stock.push(sword);
    }
    (world, keeper, stock)
}

#[allow(clippy::too_many_arguments)]
fn test_keeper_special(
    _game: &mut Game,
    _chars: &mut CharDepot,
    _db: &mut DB,
    _texts: &mut TextDepot,
    _objs: &mut ObjDepot,
    _chid: CharId,
    _me: MeRef,
    cmd: usize,
    _argument: &str,
) -> bool {
    crate::interpreter::cmd_is(cmd, "buy")
}

#[test]
fn assigning_shopkeeper_preserves_existing_special_procedure() {
    let (mut world, keeper, stock) = shop_world_with_two_swords();
    world.db.mob_index[0].func = Some(test_keeper_special);
    crate::shops::assign_the_shopkeepers(&mut world.db);
    crate::shops::assign_the_shopkeepers(&mut world.db);

    let listing = world.command("list");
    assert!(listing.contains("a training sword"), "{listing:?}");
    world.command("buy sword");
    assert_eq!(world.chars.get(world.player).get_gold(), 500);
    assert_eq!(world.chars.get(keeper).get_gold(), 100);
    assert!(world.chars.get(world.player).carrying.is_empty());
    for id in stock {
        assert_eq!(world.objs.get(id).carried_by, Some(keeper));
    }
}

#[test]
fn shopkeeper_trades_only_when_awake_in_a_configured_room() {
    let (mut world, keeper, stock) = shop_world_with_two_swords();
    world.command("north");
    world
        .db
        .char_from_room(&world.objs, world.chars.get_mut(keeper));
    world
        .db
        .char_to_room(&mut world.chars, &world.objs, keeper, 1);
    let output = world.command("buy sword");
    assert!(output.contains("cannot do that here"), "{output:?}");
    assert_eq!(world.chars.get(world.player).get_gold(), 500);
    assert_eq!(world.chars.get(keeper).get_gold(), 100);
    assert!(stock
        .iter()
        .all(|&id| world.objs.get(id).carried_by == Some(keeper)));

    world.db.shop_index[0].in_room.push(101);
    world.chars.get_mut(keeper).set_pos(Position::Sleeping);
    let output = world.command("buy sword");
    assert!(output.contains("cannot do that here"), "{output:?}");
    assert_eq!(world.chars.get(world.player).get_gold(), 500);
    assert_eq!(world.chars.get(keeper).get_gold(), 100);
    assert!(stock
        .iter()
        .all(|&id| world.objs.get(id).carried_by == Some(keeper)));

    world.chars.get_mut(keeper).set_pos(Position::Standing);
    let output = world.command("buy sword");
    assert!(
        output.contains("You now have a training sword"),
        "{output:?}"
    );
    assert_eq!(world.chars.get(world.player).get_gold(), 430);
    assert_eq!(world.chars.get(keeper).get_gold(), 170);
    assert_eq!(world.chars.get(world.player).is_carrying_n(), 1);
    assert_eq!(world.chars.get(keeper).is_carrying_n(), 1);
}

#[test]
fn skilled_thief_cannot_steal_from_sleeping_shopkeeper() {
    let (mut world, keeper, stock) = shop_world_with_two_swords();
    world.chars.get_mut(world.player).set_class(Class::Thief);
    world
        .chars
        .get_mut(world.player)
        .set_skill(crate::spells::SKILL_STEAL, 100);
    world.chars.get_mut(keeper).set_pos(Position::Sleeping);
    let output = world.command("steal sword guard");
    assert!(output.contains("Oops"), "{output:?}");
    assert!(!output.contains("Got it"), "{output:?}");
    assert_eq!(world.chars.get(world.player).get_gold(), 500);
    assert_eq!(world.chars.get(keeper).get_gold(), 100);
    assert!(world.chars.get(world.player).carrying.is_empty());
    assert_eq!(world.chars.get(keeper).is_carrying_n(), 2);
    assert!(stock
        .iter()
        .all(|&id| world.objs.get(id).carried_by == Some(keeper)));
    assert!(world.db.combat_list.is_empty());
    world.chars.get_mut(keeper).set_pos(Position::Standing);
    let output = world.command("list");
    let row = output
        .lines()
        .find(|line| line.contains("a training sword"))
        .expect("shop stock remains listed");
    assert_eq!(row.split_whitespace().nth(1), Some("2"), "{output:?}");
}

#[test]
fn awake_shopkeeper_stops_stealing_even_when_shop_is_closed() {
    for (awake, closed) in [(true, false), (true, true), (false, false)] {
        let (mut world, keeper, stock) = shop_world_with_two_swords();
        if !awake {
            world.chars.get_mut(keeper).set_pos(Position::Sleeping);
        }
        if closed {
            world.db.shop_index[0].open1 = 8;
            world.db.shop_index[0].close1 = 12;
            world.db.shop_index[0].open2 = 15;
            world.db.shop_index[0].close2 = 18;
            world.db.time_info.hours = 20;
        }
        let output = world.command("steal sword guard");
        if awake {
            assert!(output.contains("bloody thief"), "{output:?}");
            assert!(!output.contains("You have no idea"), "{output:?}");
        } else {
            assert!(
                output.contains("You have no idea how to do that"),
                "{output:?}"
            );
            assert!(!output.contains("bloody thief"), "{output:?}");
        }
        assert_eq!(world.chars.get(world.player).get_gold(), 500);
        assert_eq!(world.chars.get(keeper).get_gold(), 100);
        assert!(world.chars.get(world.player).carrying.is_empty());
        assert!(stock
            .iter()
            .all(|&id| world.objs.get(id).carried_by == Some(keeper)));
        assert!(world.db.combat_list.is_empty());
    }
}

#[test]
fn shared_keeper_damage_protection_uses_the_shop_in_its_room() {
    for (second_room, first_fights, second_fights, allowed) in [
        (false, true, false, true),
        (false, false, true, false),
        (true, false, true, true),
        (true, true, false, false),
    ] {
        let (mut world, keeper, _) = shop_world_with_two_swords();
        let (mut other_world, _, _) = shop_world_with_two_swords();
        let mut second = other_world.db.shop_index.remove(0);
        second.in_room = vec![101, NOWHERE];
        if first_fights {
            world.db.shop_index[0].bitvector |= crate::shops::WILL_START_FIGHT;
        }
        if second_fights {
            second.bitvector |= crate::shops::WILL_START_FIGHT;
        }
        world.db.shop_index.push(second);
        if second_room {
            world.command("north");
            world
                .db
                .char_from_room(&world.objs, world.chars.get_mut(keeper));
            world
                .db
                .char_to_room(&mut world.chars, &world.objs, keeper, 1);
        }
        let damage = world.game.damage(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
            world.player,
            keeper,
            10,
            crate::spells::SKILL_BASH,
        );
        assert_eq!(
            damage,
            if allowed { 10 } else { 0 },
            "second_room={second_room}, first_fights={first_fights}, second_fights={second_fights}"
        );
        assert_eq!(
            world.chars.get(keeper).get_hit(),
            if allowed { 990 } else { 1_000 }
        );
        assert_eq!(
            world.chars.get(world.player).fighting_id(),
            if allowed { Some(keeper) } else { None }
        );
    }
}

#[test]
fn shared_keeper_damage_uses_first_shop_for_overlap_and_unconfigured_rooms() {
    for (outside, first_fights, swapped) in [
        (false, false, false),
        (false, true, false),
        (false, false, true),
        (false, true, true),
        (true, false, false),
        (true, true, false),
        (true, false, true),
        (true, true, true),
    ] {
        let (mut world, keeper, stock) = shop_world_with_two_swords();
        let (mut other_world, _, _) = shop_world_with_two_swords();
        let mut second = other_world.db.shop_index.remove(0);
        if first_fights {
            world.db.shop_index[0].bitvector |= crate::shops::WILL_START_FIGHT;
        } else {
            second.bitvector |= crate::shops::WILL_START_FIGHT;
        }
        world.db.shop_index.push(second);
        if swapped {
            world.db.shop_index.swap(0, 1);
        }
        if outside {
            world.command("north");
            world
                .db
                .char_from_room(&world.objs, world.chars.get_mut(keeper));
            world
                .db
                .char_to_room(&mut world.chars, &world.objs, keeper, 1);
            let output = world.command("buy sword");
            assert!(output.contains("cannot do that here"), "{output:?}");
            assert!(stock
                .iter()
                .all(|&id| world.objs.get(id).carried_by == Some(keeper)));
        }
        let allowed = first_fights != swapped;
        let damage = world.game.damage(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
            world.player,
            keeper,
            10,
            crate::spells::SKILL_BASH,
        );
        assert_eq!(
            damage,
            if allowed { 10 } else { 0 },
            "outside={outside}, first_fights={first_fights}, swapped={swapped}"
        );
        assert_eq!(
            world.chars.get(keeper).get_hit(),
            if allowed { 990 } else { 1_000 }
        );
        assert_eq!(
            world.chars.get(world.player).fighting_id(),
            if allowed { Some(keeper) } else { None }
        );
    }
}

#[test]
fn shopkeeper_damage_protection_respects_special_and_charm() {
    for (case, protected) in [
        ("protected", true),
        ("fight", false),
        ("charmed", false),
        ("no special", false),
        ("other special", false),
    ] {
        let (mut world, keeper, _) = shop_world_with_two_swords();
        match case {
            "fight" => world.db.shop_index[0].bitvector |= crate::shops::WILL_START_FIGHT,
            "charmed" => world
                .chars
                .get_mut(keeper)
                .set_aff_flags_bits(AffectFlags::CHARM),
            "no special" => world.db.mob_index[0].func = None,
            "other special" => world.db.mob_index[0].func = Some(test_keeper_special),
            _ => {}
        }
        let damage = world.game.damage(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
            world.player,
            keeper,
            10,
            crate::spells::SKILL_BASH,
        );
        assert_eq!(damage, if protected { 0 } else { 10 }, "{case}");
        assert_eq!(
            world.chars.get(keeper).get_hit(),
            if protected { 1_000 } else { 990 },
            "{case}"
        );
        assert_eq!(
            world.chars.get(world.player).fighting_id(),
            if protected { None } else { Some(keeper) },
            "{case}"
        );
    }
}

#[test]
fn shop_with_rejected_message_templates_still_handles_transactions() {
    let (mut world, keeper, swords) = shop_world_with_two_swords();
    world.db.shop_index[0].no_such_item1 = Rc::from("");
    world.db.shop_index[0].message_buy = Rc::from("");
    let output = world.command("buy helmet");
    assert!(!output.contains("You now have"), "{output:?}");
    assert_eq!(world.chars.get(world.player).get_gold(), 500);
    assert_eq!(world.chars.get(keeper).get_gold(), 100);
    assert!(swords
        .iter()
        .all(|&id| world.objs.get(id).carried_by == Some(keeper)));
    let output = world.command("buy sword");
    assert!(
        output.contains("You now have a training sword"),
        "{output:?}"
    );
    assert_eq!(world.chars.get(world.player).get_gold(), 430);
    assert_eq!(world.chars.get(keeper).get_gold(), 170);
    assert_eq!(world.chars.get(world.player).is_carrying_n(), 1);
    assert_eq!(world.chars.get(keeper).is_carrying_n(), 1);
}

#[test]
fn shop_messages_render_literal_percent_and_placeholders() {
    let (mut world, _, _) = shop_world_with_two_swords();
    world.db.shop_index[0].no_such_item2 = Rc::from("%s absent, 100%% certain");
    let missing = world.command("sell helmet");
    assert!(missing.contains("absent, 100% certain"), "{missing:?}");
    world.db.shop_index[0].message_buy = Rc::from("%s costs %d coins; 100%% fair; %%s literal");
    let output = world.command("buy sword");
    assert!(
        output.contains("costs 70 coins; 100% fair; %s literal"),
        "{output:?}"
    );
}

#[test]
fn invalid_shop_products_do_not_hide_valid_stock_or_crash_display() {
    let (mut world, keeper, swords) = shop_world_with_two_swords();
    world.chars.get_mut(world.player).set_level(LVL_IMMORT);
    let mut prototype = ObjData {
        item_number: 0,
        name: Rc::from("training sword"),
        short_description: Rc::from("a training sword"),
        ..ObjData::default()
    };
    prototype.set_in_room(NOWHERE);
    prototype.set_obj_type(ItemType::Weapon);
    prototype.set_obj_wear(WearFlags::TAKE);
    prototype.set_obj_weight(1);
    prototype.set_obj_cost(70);
    world.db.obj_proto.push(prototype);
    world.db.obj_index.push(IndexData {
        vnum: 1000,
        number: 1,
        func: None,
    });
    world.objs.get_mut(swords[0]).item_number = 0;
    world.db.shop_index[0].producing = vec![999, -2, 0, NOTHING];
    world.db.shop_index[0].type_ = vec![crate::shops::ShopBuyData {
        type_: NOTHING as i32,
        keywords: Rc::from(""),
    }];
    let details = world.command("show shops 1");
    assert!(details.contains("<UNKNOWN> (rnum 999)"), "{details:?}");
    assert!(details.contains("<UNKNOWN> (rnum -2)"), "{details:?}");
    assert!(details.contains("a training sword (#1000)"), "{details:?}");
    let listing = world.command("list");
    assert!(
        listing.contains("Unlimited") && listing.contains("a training sword"),
        "{listing:?}"
    );
    assert_eq!(world.objs.get(swords[0]).carried_by, Some(keeper));
}

#[test]
fn show_shop_details_handles_unknown_trade_types() {
    let (mut world, _, _) = shop_world_with_two_swords();
    world.chars.get_mut(world.player).set_level(LVL_IMMORT);
    world.db.shop_index[0].producing = vec![NOTHING];
    world.db.shop_index[0].type_ = vec![
        crate::shops::ShopBuyData {
            type_: 999,
            keywords: Rc::from(""),
        },
        crate::shops::ShopBuyData {
            type_: -2,
            keywords: Rc::from("magic"),
        },
        crate::shops::ShopBuyData {
            type_: NOTHING as i32,
            keywords: Rc::from(""),
        },
    ];
    let output = world.command("show shops 1");
    assert!(output.contains("<UNKNOWN> (#999) [all]"), "{output:?}");
    assert!(output.contains("<UNKNOWN> (#-2) [magic]"), "{output:?}");
}

#[test]
fn show_shops_handles_invalid_keeper_references() {
    for keeper in [999, -2] {
        let (mut world, _, _) = shop_world_with_two_swords();
        world.chars.get_mut(world.player).set_level(LVL_IMMORT);
        world.db.shop_index[0].keeper = keeper;
        world.db.shop_index[0].producing = vec![NOTHING];
        world.db.shop_index[0].type_ = vec![crate::shops::ShopBuyData {
            type_: NOTHING as i32,
            keywords: Rc::from(""),
        }];
        let overview = world.command("show shops");
        assert!(overview.contains("<UNKNOWN>"), "{overview:?}");
        let details = world.command("show shops 1");
        assert!(
            details.contains(&format!("Shopkeeper: <UNKNOWN> (rnum {keeper})")),
            "{details:?}"
        );
        assert!(details.contains("Customers:"), "{details:?}");
    }
}

#[test]
fn show_shop_details_distinguishes_missing_and_offline_keepers() {
    let (mut world, keeper, _) = shop_world_with_two_swords();
    world.chars.get_mut(world.player).set_level(LVL_IMMORT);
    world.db.mob_protos[0].player.name = Rc::from("guard");
    world.db.shop_index[0].producing = vec![NOTHING];
    world.db.shop_index[0].type_ = vec![crate::shops::ShopBuyData {
        type_: NOTHING as i32,
        keywords: Rc::from(""),
    }];
    world.db.shop_index[0].keeper = NOBODY;
    let missing = world.command("show shops 1");
    assert!(
        missing.contains("Shopkeeper: <NONE>\r\nCustomers:"),
        "{missing:?}"
    );
    world.db.shop_index[0].keeper = 0;
    world.db.character_list.retain(|&id| id != keeper);
    let offline = world.command("show shops 1");
    assert!(offline.contains("Shopkeeper: guard (#1000)"), "{offline:?}");
    assert!(!offline.contains("<NONE>"), "{offline:?}");
    assert!(!offline.contains("Coins:"), "{offline:?}");
    world.db.character_list.push(keeper);
    world.db.shop_index[0].bank_account = 50;
    let online = world.command("show shops 1");
    assert!(online.contains("Shopkeeper: guard (#1000)"), "{online:?}");
    assert!(online.contains("Total: 150"), "{online:?}");
}

#[test]
fn show_shops_reports_configured_customers_and_stock() {
    let (mut world, _, _) = shop_world_with_two_swords();
    world.chars.get_mut(world.player).set_level(LVL_IMMORT);
    world.db.obj_index.push(IndexData {
        vnum: 1000,
        number: 0,
        func: None,
    });
    world.db.obj_proto.push(ObjData {
        item_number: 0,
        short_description: Rc::from("a special sword"),
        ..ObjData::default()
    });
    let shop = &mut world.db.shop_index[0];
    shop.in_room = vec![100, 101, NOWHERE];
    shop.producing = vec![0, NOTHING];
    shop.type_ = vec![
        crate::shops::ShopBuyData {
            type_: ItemType::Weapon as i32,
            keywords: Rc::from("magic"),
        },
        crate::shops::ShopBuyData {
            type_: NOTHING as i32,
            keywords: Rc::from(""),
        },
    ];
    shop.with_who = crate::shops::TRADE_NOEVIL | crate::shops::TRADE_NOTHIEF;
    let overview = world.command("show shops");
    assert!(overview.contains("G_NMC_W"), "{overview:?}");
    let details = world.command("show shops 1");
    assert!(
        details.contains("Start room (#100)") && details.contains("North room (#101)"),
        "{details:?}"
    );
    assert!(!details.contains("<UNKNOWN> (#-1)"), "{details:?}");
    assert!(details.contains("a special sword (#1000)"), "{details:?}");
    assert!(details.contains("WEAPON (#5) [magic]"), "{details:?}");
    assert!(
        details.contains("Good") && details.contains("Warrior"),
        "{details:?}"
    );
    assert!(
        !details.contains(", Evil") && !details.contains(", Thief"),
        "{details:?}"
    );
}

#[test]
fn show_shops_handles_empty_and_terminated_shop_lists() {
    for terminated in [false, true] {
        let (mut world, _, _) = shop_world_with_two_swords();
        world.chars.get_mut(world.player).set_level(LVL_IMMORT);
        let shop = &mut world.db.shop_index[0];
        shop.keeper = NOBODY;
        shop.in_room = if terminated { vec![NOWHERE] } else { vec![] };
        shop.producing = if terminated { vec![NOTHING] } else { vec![] };
        shop.type_ = if terminated {
            vec![crate::shops::ShopBuyData {
                type_: NOTHING as i32,
                keywords: Rc::from(""),
            }]
        } else {
            vec![]
        };
        let overview = world.command("show shops");
        assert!(overview.contains("<NONE>"), "{overview:?}");
        let details = world.command("show shops 1");
        assert!(details.contains("None!"), "{details:?}");
        assert!(details.contains("Nothing!"), "{details:?}");
        assert!(!details.contains("<UNKNOWN> (#-1)"), "{details:?}");
    }
}

#[test]
fn show_shops_dot_selects_the_shop_in_the_current_room() {
    let (mut world, _, _) = shop_world_with_two_swords();
    let (mut other_world, _, _) = shop_world_with_two_swords();
    world.chars.get_mut(world.player).set_level(LVL_IMMORT);
    world.db.shop_index[0].producing = vec![NOTHING];
    world.db.shop_index[0].type_ = vec![crate::shops::ShopBuyData {
        type_: NOTHING as i32,
        keywords: Rc::from(""),
    }];
    let mut second_shop = other_world.db.shop_index.remove(0);
    second_shop.vnum = 2;
    second_shop.keeper = NOBODY;
    second_shop.in_room = vec![101, NOWHERE];
    second_shop.producing = vec![NOTHING];
    second_shop.type_ = vec![crate::shops::ShopBuyData {
        type_: NOTHING as i32,
        keywords: Rc::from(""),
    }];
    world.db.shop_index.push(second_shop);
    let first = world.command("show shops .");
    assert!(first.contains("Vnum:       [    1]"), "{first:?}");
    world.command("north");
    let second = world.command("show shops .");
    assert!(second.contains("Vnum:       [    2]"), "{second:?}");
    world.db.world.push(room(102, "Not a shop"));
    world
        .db
        .char_from_room(&world.objs, world.chars.get_mut(world.player));
    world
        .db
        .char_to_room(&mut world.chars, &world.objs, world.player, 2);
    let missing = world.command("show shops .");
    assert!(missing.contains("This isn't a shop!"), "{missing:?}");
}

#[test]
fn show_shops_rejects_out_of_range_numbers_and_accepts_valid_shop() {
    let (mut world, _, _) = shop_world_with_two_swords();
    world.chars.get_mut(world.player).set_level(LVL_IMMORT);
    world.db.shop_index[0].producing = vec![NOTHING];
    world.db.shop_index[0].type_ = vec![crate::shops::ShopBuyData {
        type_: NOTHING as i32,
        keywords: Rc::from(""),
    }];
    for number in [
        "0",
        "-1",
        "2",
        "-2147483648",
        "2147483647",
        "999999999999999999999",
    ] {
        let output = world.command(&format!("show shops {number}"));
        assert!(
            output.contains("Illegal shop number."),
            "{number}: {output:?}"
        );
    }
    let output = world.command("show shops 1");
    assert!(output.contains("Vnum:       [    1]"), "{output:?}");
    assert!(output.contains("Rnum:"), "{output:?}");
}

#[test]
fn shared_keeper_preserves_secondary_procedure_in_each_room() {
    let (mut world, keeper, swords) = shop_world_with_two_swords();
    let (mut other_world, _, _) = shop_world_with_two_swords();
    let mut second = other_world.db.shop_index.remove(0);
    second.in_room = vec![101, NOWHERE];
    world.db.shop_index.push(second);
    world.db.mob_index[0].func = Some(test_keeper_special);
    crate::shops::assign_the_shopkeepers(&mut world.db);
    crate::shops::assign_the_shopkeepers(&mut world.db);
    world.command("north");
    world
        .db
        .char_from_room(&world.objs, world.chars.get_mut(keeper));
    world
        .db
        .char_to_room(&mut world.chars, &world.objs, keeper, 1);
    let listing = world.command("list");
    assert!(listing.contains("a training sword"), "{listing:?}");
    world.command("buy sword");
    assert_eq!(world.chars.get(world.player).get_gold(), 500);
    assert_eq!(world.chars.get(keeper).get_gold(), 100);
    assert!(swords
        .iter()
        .all(|&id| world.objs.get(id).carried_by == Some(keeper)));
}

#[test]
fn shared_keeper_uses_the_shop_configured_for_each_room() {
    let (mut world, keeper, swords) = shop_world_with_two_swords();
    let (mut other_world, _, _) = shop_world_with_two_swords();
    let mut second = other_world.db.shop_index.remove(0);
    second.vnum = 2;
    second.in_room = vec![101, NOWHERE];
    second.profit_buy = 2.0;
    second.message_buy = Rc::from("%s second shop charges %d coins");
    world.db.shop_index[0].message_buy = Rc::from("%s first shop charges %d coins");
    world.db.shop_index.push(second);
    world.db.shop_index[1].lastsort = 2;
    let first = world.command("buy sword");
    assert!(first.contains("first shop charges 70 coins"), "{first:?}");
    assert_eq!(world.db.shop_index[1].lastsort, 0);
    world.command("north");
    world
        .db
        .char_from_room(&world.objs, world.chars.get_mut(keeper));
    world
        .db
        .char_to_room(&mut world.chars, &world.objs, keeper, 1);
    let second = world.command("buy sword");
    assert!(
        second.contains("second shop charges 140 coins"),
        "{second:?}"
    );
    assert_eq!(world.db.shop_index[0].lastsort, 0);
    assert_eq!(world.chars.get(world.player).get_gold(), 290);
    assert_eq!(world.chars.get(keeper).get_gold(), 310);
    assert!(world.chars.get(keeper).carrying.is_empty());
    for id in swords {
        assert_eq!(world.objs.get(id).carried_by, Some(world.player));
    }
}

#[test]
fn shared_keeper_producing_shop_invalidates_other_shop_stock() {
    let (mut world, keeper, stock) = shop_world_with_two_swords();
    for &id in &stock {
        world.objs.get_mut(id).item_number = 0;
    }
    let mut prototype = ObjData {
        item_number: 0,
        name: Rc::from("training sword"),
        short_description: Rc::from("a training sword"),
        ..ObjData::default()
    };
    prototype.set_in_room(NOWHERE);
    prototype.set_obj_type(ItemType::Weapon);
    prototype.set_obj_wear(WearFlags::TAKE);
    prototype.set_obj_weight(1);
    prototype.set_obj_cost(70);
    world.db.obj_proto.push(prototype);
    world.db.obj_index.push(IndexData {
        vnum: 1000,
        number: 2,
        func: None,
    });
    let (mut other_world, _, _) = shop_world_with_two_swords();
    let mut second = other_world.db.shop_index.remove(0);
    second.in_room = vec![101, NOWHERE];
    second.producing = vec![0];
    world.db.shop_index.push(second);

    let first = world.command("list");
    let row = first
        .lines()
        .find(|line| line.contains("a training sword"))
        .unwrap();
    assert_eq!(row.split_whitespace().nth(1), Some("2"), "{first:?}");
    assert_eq!(world.db.shop_index[0].lastsort, 2);
    world.command("north");
    world
        .db
        .char_from_room(&world.objs, world.chars.get_mut(keeper));
    world
        .db
        .char_to_room(&mut world.chars, &world.objs, keeper, 1);
    let second = world.command("list");
    assert!(second.contains("Unlimited"), "{second:?}");
    assert_eq!(world.chars.get(keeper).is_carrying_n(), 1);
    assert_eq!(world.db.shop_index[0].lastsort, 0);
    assert_eq!(world.db.obj_index[0].number, 1);

    world.command("south");
    world
        .db
        .char_from_room(&world.objs, world.chars.get_mut(keeper));
    world
        .db
        .char_to_room(&mut world.chars, &world.objs, keeper, 0);
    let first = world.command("list");
    let row = first
        .lines()
        .find(|line| line.contains("a training sword"))
        .unwrap();
    assert_eq!(row.split_whitespace().nth(1), Some("1"), "{first:?}");
    assert_eq!(world.db.shop_index[0].lastsort, 1);
    let purchase = world.command("buy sword");
    assert!(
        purchase.contains("You now have a training sword"),
        "{purchase:?}"
    );
    assert!(world.chars.get(keeper).carrying.is_empty());
}

#[test]
fn shared_keeper_invalidates_stock_after_sales_and_keeper_commands() {
    let (mut world, keeper, swords) = shop_world_with_two_swords();
    let (mut other_world, _, _) = shop_world_with_two_swords();
    let mut second = other_world.db.shop_index.remove(0);
    second.in_room = vec![101, NOWHERE];
    second.type_ = vec![crate::shops::ShopBuyData {
        type_: ItemType::Weapon as i32,
        keywords: Rc::from(""),
    }];
    world.db.shop_index.push(second);
    let (mut third_world, _, _) = shop_world_with_two_swords();
    let mut unrelated = third_world.db.shop_index.remove(0);
    unrelated.keeper = 99;
    unrelated.lastsort = 7;
    world.db.shop_index.push(unrelated);

    world.command("buy sword");
    world.command("list");
    assert_eq!(world.db.shop_index[0].lastsort, 1);
    world.command("north");
    world
        .db
        .char_from_room(&world.objs, world.chars.get_mut(keeper));
    world
        .db
        .char_to_room(&mut world.chars, &world.objs, keeper, 1);
    world.command("list");
    assert_eq!(world.db.shop_index[1].lastsort, 1);
    let sold = world.command("sell sword");
    assert!(sold.contains("You get 35 coins"), "{sold:?}");
    assert_eq!(world.db.shop_index[0].lastsort, 0);
    assert_eq!(world.db.shop_index[1].lastsort, 2);
    assert_eq!(world.db.shop_index[2].lastsort, 7);
    assert!(swords
        .iter()
        .all(|&id| world.objs.get(id).carried_by == Some(keeper)));
    assert_eq!(world.chars.get(world.player).get_gold(), 465);
    assert_eq!(world.chars.get(keeper).get_gold(), 135);

    world.command("south");
    world
        .db
        .char_from_room(&world.objs, world.chars.get_mut(keeper));
    world
        .db
        .char_to_room(&mut world.chars, &world.objs, keeper, 0);
    let listing = world.command("list");
    let row = listing
        .lines()
        .find(|line| line.contains("a training sword"))
        .unwrap();
    assert_eq!(row.split_whitespace().nth(1), Some("2"), "{listing:?}");
    assert_eq!(world.db.shop_index[0].lastsort, 2);
    assert_eq!(world.db.shop_index[1].lastsort, 2);
    command_interpreter(
        &mut world.game,
        &mut world.db,
        &mut world.chars,
        &mut world.texts,
        &mut world.objs,
        keeper,
        "drop sword",
    );
    assert_eq!(world.db.shop_index[0].lastsort, 0);
    assert_eq!(world.db.shop_index[1].lastsort, 0);
    assert_eq!(world.db.shop_index[2].lastsort, 7);
    assert_eq!(world.chars.get(keeper).is_carrying_n(), 1);
    let listing = world.command("list");
    let row = listing
        .lines()
        .find(|line| line.contains("a training sword"))
        .unwrap();
    assert_eq!(row.split_whitespace().nth(1), Some("1"), "{listing:?}");
}

#[test]
fn shared_keeper_uses_the_first_registered_shop_in_the_same_room() {
    for swapped in [false, true] {
        let (mut world, keeper, swords) = shop_world_with_two_swords();
        let (mut other_world, _, _) = shop_world_with_two_swords();
        let mut second = other_world.db.shop_index.remove(0);
        second.vnum = 2;
        second.profit_buy = 2.0;
        second.message_buy = Rc::from("%s second shop charges %d coins");
        world.db.shop_index[0].message_buy = Rc::from("%s first shop charges %d coins");
        world.db.shop_index.push(second);
        if swapped {
            world.db.shop_index.swap(0, 1);
        }
        let output = world.command("buy sword");
        let (message, price) = if swapped {
            ("second shop charges 140 coins", 140)
        } else {
            ("first shop charges 70 coins", 70)
        };
        assert!(output.contains(message), "{output:?}");
        assert_eq!(world.chars.get(world.player).get_gold(), 500 - price);
        assert_eq!(world.chars.get(keeper).get_gold(), 100 + price);
        assert_eq!(
            swords
                .iter()
                .filter(|&&id| world.objs.get(id).carried_by == Some(world.player))
                .count(),
            1
        );
        assert_eq!(world.chars.get(keeper).is_carrying_n(), 1);
    }
}

#[test]
fn shop_uses_its_own_purchase_and_missing_item_messages() {
    let (mut world, keeper, _) = shop_world_with_two_swords();
    let (mut other_world, _, _) = shop_world_with_two_swords();
    let mut other_shop = other_world.db.shop_index.remove(0);
    other_shop.keeper = NOBODY;
    other_shop.message_buy = Rc::from("%s first shop charges %d coins");
    other_shop.no_such_item2 = Rc::from("%s first shop cannot find that");
    world.db.shop_index[0].message_buy = Rc::from("%s second shop charges %d coins");
    world.db.shop_index[0].no_such_item2 = Rc::from("%s second shop cannot find that");
    world.db.shop_index.insert(0, other_shop);

    let missing = world.command("sell helmet");
    assert!(
        missing.contains("second shop cannot find that"),
        "{missing:?}"
    );
    let purchase = world.command("buy sword");
    assert!(
        purchase.contains("second shop charges 70 coins"),
        "{purchase:?}"
    );
    assert_eq!(world.chars.get(world.player).get_gold(), 430);
    assert_eq!(world.chars.get(keeper).get_gold(), 170);
    assert_eq!(world.chars.get(world.player).is_carrying_n(), 1);
}

#[test]
fn purchase_confirmation_names_bought_item_when_player_already_carries_another() {
    let (mut world, keeper, swords) = shop_world_with_two_swords();
    let mut apple = ObjData {
        item_number: -1,
        name: Rc::from("red apple"),
        short_description: Rc::from("a red apple"),
        ..ObjData::default()
    };
    apple.set_in_room(NOWHERE);
    apple.set_obj_weight(1);
    let apple = world.objs.push(apple);
    crate::handler::obj_to_char(world.objs.get_mut(apple), world.chars.get_mut(world.player));

    let output = world.command("buy 2 sword");
    assert!(
        output.contains("You now have a training sword (x 2)."),
        "{output:?}"
    );
    assert_eq!(world.objs.get(apple).carried_by, Some(world.player));
    assert_eq!(world.chars.get(world.player).get_gold(), 360);
    assert_eq!(world.chars.get(keeper).get_gold(), 240);
    for id in swords {
        assert_eq!(world.objs.get(id).carried_by, Some(world.player));
    }
}

#[test]
fn buying_two_items_transfers_stock_and_gold_through_the_shopkeeper() {
    let (mut world, keeper, stock) = shop_world_with_two_swords();
    let output = world.command("buy 2 sword");

    assert!(
        output.contains("You now have a training sword (x 2)"),
        "{output:?}"
    );
    assert_eq!(world.chars.get(world.player).get_gold(), 360);
    assert_eq!(world.chars.get(keeper).get_gold(), 240);
    assert_eq!(world.chars.get(world.player).is_carrying_n(), 2);
    assert_eq!(world.chars.get(world.player).is_carrying_w(), 2);
    assert!(world.chars.get(keeper).carrying.is_empty());
    for item in stock {
        assert!(world.chars.get(world.player).carrying.contains(&item));
        assert_eq!(world.objs.get(item).carried_by, Some(world.player));
        assert_eq!(world.objs.get(item).in_room(), NOWHERE);
    }
}

#[test]
fn filtered_shop_list_includes_matching_final_group() {
    let (mut world, keeper, stock) = shop_world_with_two_swords();
    let output = world.command("list sword");
    assert!(output.contains("a training sword"), "{output:?}");
    assert!(!output.contains("none of those are for sale"), "{output:?}");
    let output = world.command("list helmet");
    assert!(output.contains("none of those are for sale"), "{output:?}");
    assert_eq!(world.chars.get(keeper).is_carrying_n(), 2);
    assert_eq!(world.chars.get(world.player).get_gold(), 500);
    for id in stock {
        assert_eq!(world.objs.get(id).carried_by, Some(keeper));
    }
}

#[test]
fn shopkeeper_command_invalidates_stock_sort_before_inventory_changes() {
    let (mut world, keeper, stock) = shop_world_with_two_swords();
    world.command("list");
    assert_eq!(world.db.shop_index[0].lastsort, 2);
    command_interpreter(
        &mut world.game,
        &mut world.db,
        &mut world.chars,
        &mut world.texts,
        &mut world.objs,
        keeper,
        "drop sword",
    );
    assert_eq!(world.db.shop_index[0].lastsort, 0);
    assert_eq!(world.chars.get(keeper).is_carrying_n(), 1);
    let dropped = *stock
        .iter()
        .find(|&&id| world.objs.get(id).in_room() == 0)
        .expect("dropped sword");
    assert!(world.db.world[0].contents.contains(&dropped));
    let listing = world.command("list");
    let row = listing
        .lines()
        .find(|line| line.contains("a training sword"))
        .expect("remaining sword listed");
    assert_eq!(row.split_whitespace().nth(1), Some("1"), "{listing:?}");
    assert_eq!(world.db.shop_index[0].lastsort, 1);
    let output = world.command("buy sword");
    assert!(
        output.contains("You now have a training sword"),
        "{output:?}"
    );
    assert_eq!(world.chars.get(world.player).get_gold(), 430);
    assert_eq!(world.chars.get(keeper).get_gold(), 170);
    assert_eq!(world.objs.get(dropped).in_room(), 0);
    assert_eq!(world.chars.get(world.player).is_carrying_n(), 1);
    assert!(world.chars.get(keeper).carrying.is_empty());
}

#[test]
fn shop_regroups_stock_after_item_extraction_and_replacement() {
    let (mut world, keeper, swords) = shop_world_with_two_swords();
    let mut helmet = ObjData {
        item_number: -1,
        name: Rc::from("iron helmet"),
        short_description: Rc::from("an iron helmet"),
        ..ObjData::default()
    };
    helmet.set_in_room(NOWHERE);
    helmet.set_obj_type(ItemType::Armor);
    helmet.set_obj_wear(WearFlags::TAKE);
    helmet.set_obj_weight(1);
    helmet.set_obj_cost(120);
    let helmet = world.objs.push(helmet);
    crate::handler::obj_to_char(world.objs.get_mut(helmet), world.chars.get_mut(keeper));
    world.command("list");
    assert_eq!(world.db.shop_index[0].lastsort, 3);
    world
        .db
        .extract_obj(&mut world.chars, &mut world.objs, swords[0]);
    let mut replacement = ObjData {
        item_number: -1,
        name: Rc::from("training sword"),
        short_description: Rc::from("a training sword"),
        ..ObjData::default()
    };
    replacement.set_in_room(NOWHERE);
    replacement.set_obj_type(ItemType::Weapon);
    replacement.set_obj_wear(WearFlags::TAKE);
    replacement.set_obj_weight(1);
    replacement.set_obj_cost(70);
    let replacement = world.objs.push(replacement);
    crate::handler::obj_to_char(world.objs.get_mut(replacement), world.chars.get_mut(keeper));
    let listing = world.command("list");
    let rows: Vec<_> = listing
        .lines()
        .filter(|line| line.contains("a training sword"))
        .collect();
    assert_eq!(rows.len(), 1, "{listing:?}");
    assert_eq!(rows[0].split_whitespace().nth(1), Some("2"), "{listing:?}");
    let output = world.command("buy 2 sword");
    assert!(
        output.contains("You now have a training sword (x 2)"),
        "{output:?}"
    );
    assert_eq!(world.objs.get(swords[1]).carried_by, Some(world.player));
    assert_eq!(world.objs.get(replacement).carried_by, Some(world.player));
    assert_eq!(world.objs.get(helmet).carried_by, Some(keeper));
    assert_eq!(world.chars.get(world.player).get_gold(), 360);
    assert_eq!(world.chars.get(keeper).get_gold(), 240);
}

#[test]
fn shop_skips_worthless_stock_without_breaking_later_listings() {
    for (command, removes_worthless) in [("buy sword", true), ("buy #1", false)] {
        let (mut world, keeper, swords) = shop_world_with_two_swords();
        world.objs.get_mut(swords[0]).set_obj_cost(0);
        let mut helmet = ObjData {
            item_number: -1,
            name: Rc::from("iron helmet"),
            short_description: Rc::from("an iron helmet"),
            ..ObjData::default()
        };
        helmet.set_in_room(NOWHERE);
        helmet.set_obj_type(ItemType::Armor);
        helmet.set_obj_wear(WearFlags::TAKE);
        helmet.set_obj_weight(1);
        helmet.set_obj_cost(120);
        let helmet = world.objs.push(helmet);
        crate::handler::obj_to_char(world.objs.get_mut(helmet), world.chars.get_mut(keeper));
        let listing = world.command("list");
        let rows: Vec<_> = listing
            .lines()
            .filter(|line| line.contains("a training sword"))
            .collect();
        assert_eq!(rows.len(), 1, "{listing:?}");
        assert_eq!(rows[0].split_whitespace().nth(1), Some("1"), "{listing:?}");
        let output = world.command(command);
        assert!(
            output.contains("You now have a training sword"),
            "{command}: {output:?}"
        );
        assert_eq!(world.objs.get(swords[1]).carried_by, Some(world.player));
        assert_eq!(world.chars.get(world.player).get_gold(), 430);
        assert_eq!(world.chars.get(keeper).get_gold(), 170);
        assert_eq!(
            world.chars.get(keeper).is_carrying_n(),
            if removes_worthless { 1 } else { 2 }
        );
        assert!(world.db.shop_index[0].lastsort >= 0);
        let listing = world.command("list");
        assert!(listing.contains("an iron helmet"), "{listing:?}");
        assert!(!listing.contains("a training sword"), "{listing:?}");
        assert_eq!(world.objs.get(helmet).carried_by, Some(keeper));
    }
}

#[test]
fn shop_groups_new_stock_with_existing_items_after_sorting() {
    let (mut world, keeper, stock) = shop_world_with_two_swords();
    world.command("list");
    let mut helmet = ObjData {
        item_number: -1,
        name: Rc::from("iron helmet"),
        short_description: Rc::from("an iron helmet"),
        ..ObjData::default()
    };
    helmet.set_in_room(NOWHERE);
    helmet.set_obj_type(ItemType::Armor);
    helmet.set_obj_wear(WearFlags::TAKE);
    helmet.set_obj_weight(1);
    helmet.set_obj_cost(120);
    let helmet = world.objs.push(helmet);
    crate::handler::obj_to_char(world.objs.get_mut(helmet), world.chars.get_mut(keeper));
    world.command("list");
    let mut new_sword = ObjData {
        item_number: -1,
        name: Rc::from("training sword"),
        short_description: Rc::from("a training sword"),
        ..ObjData::default()
    };
    new_sword.set_in_room(NOWHERE);
    new_sword.set_obj_type(ItemType::Weapon);
    new_sword.set_obj_wear(WearFlags::TAKE);
    new_sword.set_obj_weight(1);
    new_sword.set_obj_cost(70);
    let new_sword = world.objs.push(new_sword);
    crate::handler::obj_to_char(world.objs.get_mut(new_sword), world.chars.get_mut(keeper));

    let listing = world.command("list");
    let sword_rows: Vec<_> = listing
        .lines()
        .filter(|line| line.contains("a training sword"))
        .collect();
    assert_eq!(sword_rows.len(), 1, "{listing:?}");
    assert_eq!(
        sword_rows[0].split_whitespace().nth(1),
        Some("3"),
        "{listing:?}"
    );
    assert_eq!(
        listing
            .lines()
            .filter(|line| line.contains("an iron helmet"))
            .count(),
        1,
        "{listing:?}"
    );
    let output = world.command("buy 3 sword");
    assert!(
        output.contains("You now have a training sword (x 3)"),
        "{output:?}"
    );
    assert_eq!(world.chars.get(world.player).get_gold(), 290);
    assert_eq!(world.chars.get(keeper).get_gold(), 310);
    assert_eq!(world.objs.get(helmet).carried_by, Some(keeper));
    for id in stock.into_iter().chain([new_sword]) {
        assert_eq!(world.objs.get(id).carried_by, Some(world.player));
    }
}

#[test]
fn filtered_shop_listing_keeps_global_numbers_for_multiple_groups() {
    let (mut world, keeper, swords) = shop_world_with_two_swords();
    let mut helmet = ObjData {
        item_number: -1,
        name: Rc::from("iron helmet"),
        short_description: Rc::from("an iron helmet"),
        ..ObjData::default()
    };
    helmet.set_in_room(NOWHERE);
    helmet.set_obj_type(ItemType::Armor);
    helmet.set_obj_wear(WearFlags::TAKE);
    helmet.set_obj_weight(1);
    helmet.set_obj_cost(120);
    let helmet = world.objs.push(helmet);
    crate::handler::obj_to_char(world.objs.get_mut(helmet), world.chars.get_mut(keeper));

    let sword_listing = world.command("list sword");
    let sword_row = sword_listing
        .lines()
        .find(|line| line.contains("a training sword"))
        .expect("matching sword");
    assert_eq!(
        sword_row.split_whitespace().next(),
        Some("1)"),
        "{sword_listing:?}"
    );
    assert!(
        !sword_listing.contains("an iron helmet"),
        "{sword_listing:?}"
    );
    let helmet_listing = world.command("list helmet");
    let helmet_row = helmet_listing
        .lines()
        .find(|line| line.contains("an iron helmet"))
        .expect("matching helmet");
    assert_eq!(
        helmet_row.split_whitespace().next(),
        Some("2)"),
        "{helmet_listing:?}"
    );
    assert!(
        !helmet_listing.contains("a training sword"),
        "{helmet_listing:?}"
    );
    let missing = world.command("list shield");
    assert!(
        missing.contains("none of those are for sale"),
        "{missing:?}"
    );
    let output = world.command("buy #2");
    assert!(output.contains("You now have an iron helmet"), "{output:?}");
    assert_eq!(world.objs.get(helmet).carried_by, Some(world.player));
    assert_eq!(world.chars.get(world.player).get_gold(), 380);
    assert_eq!(world.chars.get(keeper).get_gold(), 220);
    for id in swords {
        assert_eq!(world.objs.get(id).carried_by, Some(keeper));
    }
}

#[test]
fn shop_lists_drink_contents_and_remaining_wand_or_staff_charges() {
    for (item_type, value1, value2, expected, unexpected) in [
        (
            ItemType::Drinkcon,
            1,
            2,
            "a test item of wine",
            "partially used",
        ),
        (ItemType::Drinkcon, 0, 2, "a test item", "of wine"),
        (
            ItemType::Wand,
            5,
            2,
            "a test item (partially used)",
            "of wine",
        ),
        (ItemType::Wand, 5, 5, "a test item", "partially used"),
        (
            ItemType::Staff,
            5,
            2,
            "a test item (partially used)",
            "of wine",
        ),
        (ItemType::Staff, 5, 5, "a test item", "partially used"),
    ] {
        let (mut world, keeper, stock) = shop_world_with_two_swords();
        for &id in &stock {
            let item = world.objs.get_mut(id);
            item.name = Rc::from("test item");
            item.short_description = Rc::from("a test item");
            item.set_obj_type(item_type);
            item.set_obj_val(1, value1);
            item.set_obj_val(2, value2);
        }
        let listing = world.command("list");
        assert!(listing.contains(expected), "{listing:?}");
        assert!(!listing.contains(unexpected), "{listing:?}");
        let output = world.command("buy #1");
        assert!(output.contains("You now have a test item"), "{output:?}");
        let bought = world.chars.get(world.player).carrying[0];
        assert!(stock.contains(&bought));
        assert_eq!(
            (
                world.objs.get(bought).get_obj_val(1),
                world.objs.get(bought).get_obj_val(2)
            ),
            (value1, value2)
        );
        assert_eq!(world.chars.get(world.player).get_gold(), 430);
        assert_eq!(world.chars.get(keeper).get_gold(), 170);
    }
}

#[test]
fn shop_can_buy_nth_distinct_item_matching_a_name() {
    for (command, quantity) in [("buy 2.sword", 1), ("buy 2 2.sword", 2)] {
        let (mut world, keeper, swords) = shop_world_with_two_swords();
        let mut special = ObjData {
            item_number: -1,
            name: Rc::from("special sword"),
            short_description: Rc::from("a special sword"),
            ..ObjData::default()
        };
        special.set_in_room(NOWHERE);
        special.set_obj_type(ItemType::Weapon);
        special.set_obj_wear(WearFlags::TAKE);
        special.set_obj_weight(1);
        special.set_obj_cost(90);
        let special = world.objs.push(special);
        crate::handler::obj_to_char(world.objs.get_mut(special), world.chars.get_mut(keeper));
        let output = world.command("buy 0.sword");
        assert!(output.contains("no such item"), "{output:?}");
        let output = world.command(command);
        assert!(
            output.contains("You now have a special sword"),
            "{command}: {output:?}"
        );
        if quantity == 2 {
            assert!(output.contains("I only have 1 to sell you."), "{output:?}");
        }
        assert_eq!(world.objs.get(special).carried_by, Some(world.player));
        assert_eq!(world.chars.get(world.player).get_gold(), 410);
        assert_eq!(world.chars.get(keeper).get_gold(), 190);
        for id in swords {
            assert_eq!(world.objs.get(id).carried_by, Some(keeper));
        }
    }
}

#[test]
fn shop_listing_numbers_select_distinct_groups_after_duplicates() {
    let (mut world, keeper, swords) = shop_world_with_two_swords();
    let mut helmet = ObjData {
        item_number: -1,
        name: Rc::from("iron helmet"),
        short_description: Rc::from("an iron helmet"),
        ..ObjData::default()
    };
    helmet.set_in_room(NOWHERE);
    helmet.set_obj_type(ItemType::Armor);
    helmet.set_obj_wear(WearFlags::TAKE);
    helmet.set_obj_weight(1);
    helmet.set_obj_cost(120);
    let helmet = world.objs.push(helmet);
    crate::handler::obj_to_char(world.objs.get_mut(helmet), world.chars.get_mut(keeper));

    let listing = world.command("list");
    let rows: Vec<_> = listing
        .lines()
        .filter(|line| line.contains("a training sword") || line.contains("an iron helmet"))
        .collect();
    assert_eq!(rows.len(), 2, "{listing:?}");
    let sword_row = rows
        .iter()
        .find(|line| line.contains("a training sword"))
        .unwrap();
    assert_eq!(
        sword_row.split_whitespace().nth(1),
        Some("2"),
        "{listing:?}"
    );
    let helmet_row = rows
        .iter()
        .find(|line| line.contains("an iron helmet"))
        .unwrap();
    let number: usize = helmet_row
        .split_whitespace()
        .next()
        .unwrap()
        .trim_end_matches(')')
        .parse()
        .unwrap();
    assert_eq!(number, 2, "{listing:?}");
    let output = world.command(&format!("buy #{number}"));
    assert!(
        output.contains("You now have an iron helmet"),
        "{listing:?} {output:?}"
    );
    assert_eq!(world.objs.get(helmet).carried_by, Some(world.player));
    assert_eq!(world.chars.get(world.player).get_gold(), 380);
    assert_eq!(world.chars.get(keeper).get_gold(), 220);
    for id in swords {
        assert_eq!(world.objs.get(id).carried_by, Some(keeper));
    }
}

#[test]
fn buying_by_shop_listing_number_transfers_items_and_gold() {
    for (command, quantity) in [("buy #1", 1), ("buy 1", 1), ("buy 2 1", 2)] {
        let (mut world, keeper, stock) = shop_world_with_two_swords();
        let output = world.command(command);

        assert!(
            output.contains("You now have a training sword"),
            "{command}: {output:?}"
        );
        assert_eq!(
            world.chars.get(world.player).get_gold(),
            500 - 70 * quantity
        );
        assert_eq!(world.chars.get(keeper).get_gold(), 100 + 70 * quantity);
        assert_eq!(
            world.chars.get(world.player).is_carrying_n(),
            quantity as u8
        );
        assert_eq!(
            world.chars.get(keeper).is_carrying_n(),
            (2 - quantity) as u8
        );
        assert_eq!(
            stock
                .iter()
                .filter(|&&id| world.objs.get(id).carried_by == Some(world.player))
                .count(),
            quantity as usize
        );
    }
}

#[test]
fn shop_rejects_nonpositive_transaction_quantities_without_moving_stock() {
    for (command, message) in [
        (
            "buy -1 sword",
            "A negative amount?  Try selling me something.",
        ),
        ("buy 0 sword", "What do you want to buy??"),
        ("sell -1 sword", "A negative amount?  Try buying something."),
        ("sell 0 sword", "What do you want to sell??"),
    ] {
        let (mut world, keeper, stock) = shop_world_with_two_swords();
        let output = world.command(command);
        assert!(output.contains(message), "{command}: {output:?}");
        assert_eq!(world.chars.get(world.player).get_gold(), 500);
        assert_eq!(world.chars.get(keeper).get_gold(), 100);
        assert!(world.chars.get(world.player).carrying.is_empty());
        for id in stock {
            assert_eq!(world.objs.get(id).carried_by, Some(keeper));
        }
    }
}

#[test]
fn shop_purchase_stops_when_matching_stock_runs_out_or_changes() {
    for different_item_remains in [false, true] {
        let (mut world, keeper, stock) = shop_world_with_two_swords();
        let alternate = if different_item_remains {
            let mut item = ObjData {
                item_number: -1,
                name: Rc::from("training sword"),
                short_description: Rc::from("a costly training sword"),
                ..ObjData::default()
            };
            item.set_in_room(NOWHERE);
            item.set_obj_type(ItemType::Weapon);
            item.set_obj_wear(WearFlags::TAKE);
            item.set_obj_weight(1);
            item.set_obj_cost(90);
            let id = world.objs.push(item);
            crate::handler::obj_to_char(world.objs.get_mut(id), world.chars.get_mut(keeper));
            Some(id)
        } else {
            None
        };
        let output = world.command("buy 3 sword");
        assert!(output.contains("I only have 2 to sell you."), "{output:?}");
        assert!(
            output.contains("You now have a training sword (x 2)."),
            "{output:?}"
        );
        assert_eq!(world.chars.get(world.player).get_gold(), 360);
        assert_eq!(world.chars.get(keeper).get_gold(), 240);
        assert_eq!(world.chars.get(world.player).is_carrying_n(), 2);
        assert_eq!(
            world.chars.get(keeper).is_carrying_n(),
            u8::from(different_item_remains)
        );
        for id in stock {
            assert_eq!(world.objs.get(id).carried_by, Some(world.player));
        }
        if let Some(id) = alternate {
            assert_eq!(world.objs.get(id).carried_by, Some(keeper));
        }
    }
}

#[test]
fn shopkeeper_requires_visibility_of_invisible_customer() {
    let (mut world, keeper, stock) = shop_world_with_two_swords();
    world
        .chars
        .get_mut(world.player)
        .set_aff_flags_bits(AffectFlags::INVISIBLE);
    for command in ["list", "buy sword"] {
        let output = world.command(command);
        assert!(
            output.contains(crate::shops::MSG_NO_SEE_CHAR),
            "{command}: {output:?}"
        );
        assert_eq!(world.chars.get(world.player).get_gold(), 500);
        assert_eq!(world.chars.get(keeper).get_gold(), 100);
        assert!(world.chars.get(world.player).carrying.is_empty());
        assert!(stock
            .iter()
            .all(|&id| world.objs.get(id).carried_by == Some(keeper)));
    }
    world
        .chars
        .get_mut(keeper)
        .set_aff_flags_bits(AffectFlags::DETECT_INVIS);
    let listing = world.command("list");
    assert!(listing.contains("a training sword"), "{listing:?}");
    let output = world.command("buy sword");
    assert!(
        output.contains("You now have a training sword"),
        "{output:?}"
    );
    assert_eq!(world.chars.get(world.player).get_gold(), 430);
    assert_eq!(world.chars.get(keeper).get_gold(), 170);
    assert_eq!(world.chars.get(world.player).is_carrying_n(), 1);
    assert_eq!(world.chars.get(keeper).is_carrying_n(), 1);
}

#[test]
fn shop_transactions_require_customer_to_see_invisible_items() {
    let (mut world, keeper, stock) = shop_world_with_two_swords();
    world.db.shop_index[0].type_ = vec![
        crate::shops::ShopBuyData {
            type_: ItemType::Weapon as i32,
            keywords: Rc::from(""),
        },
        crate::shops::ShopBuyData {
            type_: NOTHING as i32,
            keywords: Rc::from(""),
        },
    ];
    for &id in &stock {
        world
            .objs
            .get_mut(id)
            .set_obj_extra_bit(ExtraFlags::INVISIBLE);
    }
    let listing = world.command("list");
    assert!(listing.contains("nothing for sale"), "{listing:?}");
    for command in ["buy sword", "buy #1"] {
        let output = world.command(command);
        assert!(output.contains("no such item"), "{command}: {output:?}");
        assert_eq!(world.chars.get(world.player).get_gold(), 500);
        assert_eq!(world.chars.get(keeper).get_gold(), 100);
        assert!(stock
            .iter()
            .all(|&id| world.objs.get(id).carried_by == Some(keeper)));
    }
    world
        .chars
        .get_mut(world.player)
        .set_aff_flags_bits(AffectFlags::DETECT_INVIS);
    let listing = world.command("list");
    assert!(listing.contains("a training sword"), "{listing:?}");
    let output = world.command("buy #1");
    assert!(
        output.contains("You now have a training sword"),
        "{output:?}"
    );
    let bought = world.chars.get(world.player).carrying[0];
    assert!(stock.contains(&bought));
    world
        .chars
        .get_mut(world.player)
        .remove_aff_flags(AffectFlags::DETECT_INVIS);
    let output = world.command("sell sword");
    assert!(output.contains("no such item"), "{output:?}");
    assert_eq!(world.objs.get(bought).carried_by, Some(world.player));
    assert_eq!(world.chars.get(world.player).get_gold(), 430);
    assert_eq!(world.chars.get(keeper).get_gold(), 170);
    world
        .chars
        .get_mut(world.player)
        .set_aff_flags_bits(AffectFlags::DETECT_INVIS);
    let output = world.command("sell sword");
    assert!(output.contains("You get 35 coins"), "{output:?}");
    assert_eq!(world.objs.get(bought).carried_by, Some(keeper));
    assert_eq!(world.chars.get(world.player).get_gold(), 465);
    assert_eq!(world.chars.get(keeper).get_gold(), 135);
}

#[test]
fn god_shop_purchases_bypass_trade_restrictions_and_do_not_move_gold() {
    for (level, is_god) in [(LVL_IMMORT, false), (LVL_GOD, true)] {
        let (mut world, keeper, stock) = shop_world_with_two_swords();
        world.chars.get_mut(world.player).set_level(level);
        world.chars.get_mut(world.player).set_alignment(0);
        world.chars.get_mut(world.player).set_class(Class::Warrior);
        world.chars.get_mut(world.player).set_gold(0);
        world.db.shop_index[0].with_who =
            crate::shops::TRADE_NONEUTRAL | crate::shops::TRADE_NOWARRIOR;
        let output = world.command("buy 2 sword");
        if is_god {
            assert!(
                output.contains("You now have a training sword (x 2)"),
                "{output:?}"
            );
            assert_eq!(world.chars.get(world.player).is_carrying_n(), 2);
            assert_eq!(world.chars.get(keeper).is_carrying_n(), 0);
        } else {
            assert!(
                output.contains(crate::shops::MSG_NO_SELL_ALIGN),
                "{output:?}"
            );
            assert!(world.chars.get(world.player).carrying.is_empty());
            assert_eq!(world.chars.get(keeper).is_carrying_n(), 2);
        }
        assert_eq!(world.chars.get(world.player).get_gold(), 0);
        assert_eq!(world.chars.get(keeper).get_gold(), 100);
        for id in stock {
            assert_eq!(
                world.objs.get(id).carried_by,
                Some(if is_god { world.player } else { keeper })
            );
        }
    }
}

#[test]
fn shop_trade_restrictions_reject_matching_alignment_and_class() {
    for (flag, alignment, class, refusal) in [
        (
            crate::shops::TRADE_NOGOOD,
            350,
            Class::Warrior,
            crate::shops::MSG_NO_SELL_ALIGN,
        ),
        (
            crate::shops::TRADE_NOEVIL,
            -350,
            Class::Warrior,
            crate::shops::MSG_NO_SELL_ALIGN,
        ),
        (
            crate::shops::TRADE_NONEUTRAL,
            0,
            Class::Warrior,
            crate::shops::MSG_NO_SELL_ALIGN,
        ),
        (
            crate::shops::TRADE_NOMAGIC_USER,
            0,
            Class::MagicUser,
            crate::shops::MSG_NO_SELL_CLASS,
        ),
        (
            crate::shops::TRADE_NOCLERIC,
            0,
            Class::Cleric,
            crate::shops::MSG_NO_SELL_CLASS,
        ),
        (
            crate::shops::TRADE_NOTHIEF,
            0,
            Class::Thief,
            crate::shops::MSG_NO_SELL_CLASS,
        ),
        (
            crate::shops::TRADE_NOWARRIOR,
            0,
            Class::Warrior,
            crate::shops::MSG_NO_SELL_CLASS,
        ),
    ] {
        let (mut world, keeper, stock) = shop_world_with_two_swords();
        world.chars.get_mut(world.player).set_alignment(alignment);
        world.chars.get_mut(world.player).set_class(class);
        world.chars.get_mut(keeper).set_class(class);
        let npc = world.chars.get(keeper);
        assert!(!npc.is_magic_user() && !npc.is_cleric() && !npc.is_thief() && !npc.is_warrior());
        world.db.shop_index[0].with_who = flag;
        let output = world.command("buy sword");
        assert!(output.contains(refusal), "flag {flag}: {output:?}");
        assert_eq!(world.chars.get(world.player).get_gold(), 500);
        assert_eq!(world.chars.get(keeper).get_gold(), 100);
        assert!(world.chars.get(world.player).carrying.is_empty());
        for &id in &stock {
            assert_eq!(world.objs.get(id).carried_by, Some(keeper));
        }
        world.db.shop_index[0].with_who = 0;
        let output = world.command("buy sword");
        assert!(
            output.contains("You now have a training sword"),
            "flag {flag}: {output:?}"
        );
        assert_eq!(world.chars.get(world.player).get_gold(), 430);
        assert_eq!(world.chars.get(keeper).get_gold(), 170);
    }
}

#[test]
fn shop_purchase_respects_item_count_and_weight_limits() {
    for (limit, space, expected_message) in [
        ("count", 0, "You can't carry any more items."),
        ("count", 1, "You can only hold 1."),
        ("weight", 0, "You can't carry that much weight."),
        ("weight", 1, "You can only carry 1."),
    ] {
        let (mut world, keeper, stock) = shop_world_with_two_swords();
        let count = if limit == "count" {
            world.chars.get(world.player).can_carry_n() - space
        } else {
            1
        };
        let weight = if limit == "weight" {
            i32::from(world.chars.get(world.player).can_carry_w()) - space
        } else {
            0
        };
        for _ in 0..count {
            let mut item = ObjData {
                name: Rc::from("baggage"),
                short_description: Rc::from("some baggage"),
                ..ObjData::default()
            };
            item.set_in_room(NOWHERE);
            item.set_obj_weight(weight);
            let id = world.objs.push(item);
            crate::handler::obj_to_char(world.objs.get_mut(id), world.chars.get_mut(world.player));
        }
        let output = world.command("buy 2 sword");
        assert!(
            output.contains(expected_message),
            "{limit} {space}: {output:?}"
        );
        assert_eq!(world.chars.get(world.player).get_gold(), 500 - 70 * space);
        assert_eq!(world.chars.get(keeper).get_gold(), 100 + 70 * space);
        assert_eq!(
            stock
                .iter()
                .filter(|&&id| world.objs.get(id).carried_by == Some(world.player))
                .count(),
            space as usize
        );
        assert_eq!(
            stock
                .iter()
                .filter(|&&id| world.objs.get(id).carried_by == Some(keeper))
                .count(),
            (2 - space) as usize
        );
    }
}

#[test]
fn shop_sells_only_the_quantity_the_player_can_afford() {
    let (mut world, keeper, stock) = shop_world_with_two_swords();
    world.chars.get_mut(world.player).set_gold(70);

    let output = world.command("buy 2 sword");

    assert!(output.contains("You can only afford 1"), "{output:?}");
    assert!(
        output.contains("You now have a training sword"),
        "{output:?}"
    );
    assert_eq!(world.chars.get(world.player).get_gold(), 0);
    assert_eq!(world.chars.get(keeper).get_gold(), 170);
    assert_eq!(world.chars.get(world.player).is_carrying_n(), 1);
    assert_eq!(world.chars.get(keeper).is_carrying_n(), 1);
    assert_eq!(
        stock
            .iter()
            .filter(|&&id| world.objs.get(id).carried_by == Some(world.player))
            .count(),
        1
    );
    assert_eq!(
        stock
            .iter()
            .filter(|&&id| world.objs.get(id).carried_by == Some(keeper))
            .count(),
        1
    );
}

#[test]
fn shopkeeper_reacts_to_unaffordable_purchase_without_transferring_stock() {
    for temper in [0, 1, 2] {
        let (mut world, keeper, stock) = shop_world_with_two_swords();
        world.db.shop_index[0].temper1 = temper;
        world.chars.get_mut(world.player).set_gold(0);
        let output = world.command("buy sword");
        assert!(output.contains("no cash"), "temper {temper}: {output:?}");
        if temper == 1 {
            assert!(output.contains("smokes on his joint."), "{output:?}");
        }
        assert_eq!(world.chars.get(world.player).get_gold(), 0);
        assert_eq!(world.chars.get(keeper).get_gold(), 100);
        assert!(world.chars.get(world.player).carrying.is_empty());
        for id in stock {
            assert_eq!(world.objs.get(id).carried_by, Some(keeper));
        }
    }
}

#[test]
fn shop_rejects_purchase_when_player_cannot_afford_one_item() {
    let (mut world, keeper, stock) = shop_world_with_two_swords();
    world.chars.get_mut(world.player).set_gold(0);

    let output = world.command("buy sword");

    assert!(output.contains("no cash"), "{output:?}");
    assert_eq!(world.chars.get(world.player).get_gold(), 0);
    assert_eq!(world.chars.get(keeper).get_gold(), 100);
    assert!(world.chars.get(world.player).carrying.is_empty());
    assert_eq!(world.chars.get(keeper).is_carrying_n(), 2);
    for id in stock {
        assert_eq!(world.objs.get(id).carried_by, Some(keeper));
    }
}

#[test]
fn producing_shop_replenishes_purchases_and_absorbs_returned_stock() {
    let (mut world, keeper, stock) = shop_world_with_two_swords();
    crate::handler::obj_from_char(&mut world.chars, world.objs.get_mut(stock[1]));
    world.objs.get_mut(stock[0]).item_number = 0;
    let mut prototype = ObjData {
        item_number: 0,
        name: Rc::from("training sword"),
        short_description: Rc::from("a training sword"),
        ..ObjData::default()
    };
    prototype.set_in_room(NOWHERE);
    prototype.set_obj_type(ItemType::Weapon);
    prototype.set_obj_wear(WearFlags::TAKE);
    prototype.set_obj_weight(1);
    prototype.set_obj_cost(70);
    world.db.obj_proto.push(prototype);
    world.db.obj_index.push(IndexData {
        vnum: 1000,
        number: 1,
        func: None,
    });
    world.db.shop_index[0].producing = vec![0];
    world.db.shop_index[0].type_ = vec![
        crate::shops::ShopBuyData {
            type_: ItemType::Weapon as i32,
            keywords: Rc::from(""),
        },
        crate::shops::ShopBuyData {
            type_: NOTHING as i32,
            keywords: Rc::from(""),
        },
    ];

    let listing = world.command("list");
    assert!(
        listing.contains("Unlimited") && listing.contains("a training sword"),
        "{listing:?}"
    );
    let output = world.command("buy 3 sword");
    assert!(
        output.contains("You now have a training sword (x 3)."),
        "{output:?}"
    );
    assert_eq!(world.chars.get(world.player).get_gold(), 290);
    assert_eq!(world.chars.get(keeper).get_gold(), 310);
    assert_eq!(world.chars.get(world.player).is_carrying_n(), 3);
    assert_eq!(world.chars.get(keeper).carrying, vec![stock[0]]);
    assert_eq!(world.db.obj_index[0].number, 4);
    assert!(world
        .chars
        .get(world.player)
        .carrying
        .iter()
        .all(|&id| id != stock[0] && world.objs.get(id).carried_by == Some(world.player)));

    let output = world.command("sell sword");
    assert!(output.contains("You get 35 coins"), "{output:?}");
    assert_eq!(world.chars.get(world.player).get_gold(), 325);
    assert_eq!(world.chars.get(keeper).get_gold(), 275);
    assert_eq!(world.chars.get(world.player).is_carrying_n(), 2);
    assert_eq!(world.chars.get(keeper).carrying, vec![stock[0]]);
    assert_eq!(world.db.obj_index[0].number, 3);

    let altered = world.chars.get(world.player).carrying[0];
    world.objs.get_mut(altered).set_obj_cost(90);
    let output = world.command("sell sword");
    assert!(output.contains("You get 45 coins"), "{output:?}");
    assert_eq!(world.objs.get(altered).carried_by, Some(keeper));
    assert_eq!(world.chars.get(world.player).get_gold(), 370);
    assert_eq!(world.chars.get(keeper).get_gold(), 230);
    assert_eq!(world.db.obj_index[0].number, 3);
    assert_eq!(world.chars.get(keeper).is_carrying_n(), 2);
    let listing = world.command("list");
    let rows: Vec<_> = listing
        .lines()
        .filter(|line| line.contains("a training sword"))
        .collect();
    assert_eq!(rows.len(), 2, "{listing:?}");
    assert!(rows[0].contains("Unlimited"), "{listing:?}");
    assert_eq!(rows[1].split_whitespace().last(), Some("90"), "{listing:?}");
    let output = world.command("buy #2");
    assert!(
        output.contains("You now have a training sword"),
        "{output:?}"
    );
    assert_eq!(world.objs.get(altered).carried_by, Some(world.player));
    assert_eq!(world.chars.get(world.player).get_gold(), 280);
    assert_eq!(world.chars.get(keeper).get_gold(), 320);
    assert_eq!(world.chars.get(keeper).carrying, vec![stock[0]]);
    assert_eq!(world.db.obj_index[0].number, 3);
}

#[test]
fn shop_deposits_excess_purchase_proceeds_only_when_banking_enabled() {
    for (uses_bank, starting_cash, expected_cash, expected_bank) in [
        (true, 14_930, 15_000, 100),
        (true, 14_950, 15_000, 120),
        (false, 14_950, 15_020, 100),
    ] {
        let (mut world, keeper, stock) = shop_world_with_two_swords();
        world.chars.get_mut(keeper).set_gold(starting_cash);
        world.db.shop_index[0].bank_account = 100;
        if uses_bank {
            world.db.shop_index[0].bitvector |= crate::shops::WILL_BANK_MONEY;
        }
        let output = world.command("buy sword");
        assert!(
            output.contains("You now have a training sword"),
            "{output:?}"
        );
        assert_eq!(world.chars.get(world.player).get_gold(), 430);
        assert_eq!(world.chars.get(keeper).get_gold(), expected_cash);
        assert_eq!(world.db.shop_index[0].bank_account, expected_bank);
        assert_eq!(expected_cash + expected_bank, starting_cash + 170);
        assert_eq!(
            stock
                .iter()
                .filter(|&&id| world.objs.get(id).carried_by == Some(world.player))
                .count(),
            1
        );
    }
}

#[test]
fn shop_sale_uses_bank_funds_only_when_total_covers_price() {
    for (bank, succeeds) in [(30, true), (24, false)] {
        let (mut world, keeper, _) = shop_world_with_two_swords();
        world.db.shop_index[0].type_ = vec![
            crate::shops::ShopBuyData {
                type_: ItemType::Weapon as i32,
                keywords: Rc::from(""),
            },
            crate::shops::ShopBuyData {
                type_: NOTHING as i32,
                keywords: Rc::from(""),
            },
        ];
        world.command("buy sword");
        let item = world.chars.get(world.player).carrying[0];
        world.chars.get_mut(keeper).set_gold(10);
        world.db.shop_index[0].bank_account = bank;

        let output = world.command("sell sword");
        if succeeds {
            assert!(output.contains("You get 35 coins"), "{output:?}");
            assert_eq!(world.objs.get(item).carried_by, Some(keeper));
            assert_eq!(world.chars.get(world.player).get_gold(), 465);
            assert_eq!(world.chars.get(keeper).get_gold(), 5);
            assert_eq!(world.db.shop_index[0].bank_account, 0);
        } else {
            assert!(output.contains("no cash"), "{output:?}");
            assert_eq!(world.objs.get(item).carried_by, Some(world.player));
            assert_eq!(world.chars.get(world.player).get_gold(), 430);
            assert_eq!(world.chars.get(keeper).get_gold(), 10);
            assert_eq!(world.db.shop_index[0].bank_account, bank);
        }
    }
}

#[test]
fn shop_with_no_matching_trade_rules_rejects_sales_safely() {
    for rules in [
        vec![],
        vec![crate::shops::ShopBuyData {
            type_: NOTHING as i32,
            keywords: Rc::from(""),
        }],
        vec![crate::shops::ShopBuyData {
            type_: ItemType::Armor as i32,
            keywords: Rc::from(""),
        }],
    ] {
        let (mut world, keeper, _) = shop_world_with_two_swords();
        world.command("buy sword");
        let sword = world.chars.get(world.player).carrying[0];
        world.db.shop_index[0].type_ = rules;
        for command in ["value sword", "sell sword"] {
            let output = world.command(command);
            assert!(output.contains("not buying"), "{command}: {output:?}");
            assert_eq!(world.objs.get(sword).carried_by, Some(world.player));
            assert_eq!(world.chars.get(world.player).get_gold(), 430);
            assert_eq!(world.chars.get(keeper).get_gold(), 170);
            assert_eq!(world.chars.get(keeper).is_carrying_n(), 1);
        }
    }
}

#[test]
fn shop_refuses_worthless_unsellable_and_depleted_items() {
    for (item_type, cost, no_sell, refusal) in [
        (ItemType::Weapon, 0, false, "that thing is worthless"),
        (ItemType::Weapon, -1, false, "that thing is worthless"),
        (ItemType::Weapon, 70, true, "not buying"),
        (
            ItemType::Wand,
            70,
            false,
            crate::shops::MSG_NO_USED_WANDSTAFF,
        ),
        (
            ItemType::Staff,
            70,
            false,
            crate::shops::MSG_NO_USED_WANDSTAFF,
        ),
    ] {
        let (mut world, keeper, _) = shop_world_with_two_swords();
        world.command("buy sword");
        let item = world.chars.get(world.player).carrying[0];
        let item_data = world.objs.get_mut(item);
        item_data.set_obj_type(item_type);
        item_data.set_obj_cost(cost);
        item_data.set_obj_val(2, 0);
        if no_sell {
            item_data.set_obj_extra_bit(ExtraFlags::NOSELL);
        }
        world.db.shop_index[0].type_ = vec![
            crate::shops::ShopBuyData {
                type_: item_type as i32,
                keywords: Rc::from(""),
            },
            crate::shops::ShopBuyData {
                type_: NOTHING as i32,
                keywords: Rc::from(""),
            },
        ];
        for command in ["value sword", "sell sword"] {
            let output = world.command(command);
            assert!(output.contains(refusal), "{command}: {output:?}");
            assert_eq!(world.objs.get(item).carried_by, Some(world.player));
            assert_eq!(world.chars.get(world.player).get_gold(), 430);
            assert_eq!(world.chars.get(keeper).get_gold(), 170);
            assert_eq!(world.chars.get(keeper).is_carrying_n(), 1);
        }
    }
}

#[test]
fn shop_values_and_buys_the_numbered_inventory_item() {
    let (mut world, keeper, _) = shop_world_with_two_swords();
    world.db.shop_index[0].type_ = vec![
        crate::shops::ShopBuyData {
            type_: ItemType::Weapon as i32,
            keywords: Rc::from(""),
        },
        crate::shops::ShopBuyData {
            type_: NOTHING as i32,
            keywords: Rc::from(""),
        },
    ];
    world.command("buy 2 sword");
    let first = world.chars.get(world.player).carrying[0];
    let second = world.chars.get(world.player).carrying[1];
    world.objs.get_mut(second).set_obj_cost(120);
    let quote = world.command("value 2.sword");
    assert!(quote.contains("I'll give you 60 gold coins"), "{quote:?}");
    assert_eq!(world.objs.get(first).carried_by, Some(world.player));
    assert_eq!(world.objs.get(second).carried_by, Some(world.player));
    let output = world.command("sell 2.sword");
    assert!(output.contains("You get 60 coins"), "{output:?}");
    assert!(
        output.contains("The shopkeeper now has a sword."),
        "{output:?}"
    );
    assert_eq!(world.objs.get(first).carried_by, Some(world.player));
    assert_eq!(world.objs.get(second).carried_by, Some(keeper));
    assert_eq!(world.chars.get(world.player).get_gold(), 420);
    assert_eq!(world.chars.get(keeper).get_gold(), 180);
    assert_eq!(world.chars.get(world.player).is_carrying_n(), 1);
    assert_eq!(world.chars.get(keeper).is_carrying_n(), 1);
}

#[test]
fn shop_trade_keywords_control_valuation_and_sale() {
    for (name, magical, accepted) in [
        ("training sword", false, false),
        ("training sword", true, true),
        ("training axe", false, true),
        ("training mace", true, false),
    ] {
        let (mut world, keeper, _) = shop_world_with_two_swords();
        world.command("buy sword");
        let item = world.chars.get(world.player).carrying[0];
        world.objs.get_mut(item).name = Rc::from(name);
        if magical {
            world
                .objs
                .get_mut(item)
                .set_obj_extra_bit(ExtraFlags::MAGIC);
        }
        world.db.shop_index[0].type_ = vec![
            crate::shops::ShopBuyData {
                type_: ItemType::Weapon as i32,
                keywords: Rc::from("(sword & magic) | axe"),
            },
            crate::shops::ShopBuyData {
                type_: NOTHING as i32,
                keywords: Rc::from(""),
            },
        ];
        let quote = world.command("value training");
        assert!(
            quote.contains(if accepted {
                "I'll give you 35 gold coins"
            } else {
                "not buying"
            }),
            "{name}: {quote:?}"
        );
        assert_eq!(world.objs.get(item).carried_by, Some(world.player));
        assert_eq!(world.chars.get(world.player).get_gold(), 430);
        assert_eq!(world.chars.get(keeper).get_gold(), 170);
        let output = world.command("sell training");
        assert!(
            output.contains(if accepted {
                "You get 35 coins"
            } else {
                "not buying"
            }),
            "{name}: {output:?}"
        );
        assert_eq!(
            world.objs.get(item).carried_by,
            Some(if accepted { keeper } else { world.player })
        );
        assert_eq!(
            world.chars.get(world.player).get_gold(),
            if accepted { 465 } else { 430 }
        );
        assert_eq!(
            world.chars.get(keeper).get_gold(),
            if accepted { 135 } else { 170 }
        );
    }
}

#[test]
fn shop_buys_only_items_player_has_when_sale_quantity_exceeds_inventory() {
    let (mut world, keeper, swords) = shop_world_with_two_swords();
    world.db.shop_index[0].type_ = vec![
        crate::shops::ShopBuyData {
            type_: ItemType::Weapon as i32,
            keywords: Rc::from(""),
        },
        crate::shops::ShopBuyData {
            type_: NOTHING as i32,
            keywords: Rc::from(""),
        },
    ];
    world.command("buy 2 sword");
    assert_eq!(world.chars.get(world.player).get_gold(), 360);
    let output = world.command("sell 3 sword");
    assert!(output.contains("You only have 2 of those."), "{output:?}");
    assert!(output.contains("You get 70 coins"), "{output:?}");
    assert!(
        output.contains("The shopkeeper now has a sword (x 2)."),
        "{output:?}"
    );
    assert_eq!(world.chars.get(world.player).get_gold(), 430);
    assert_eq!(world.chars.get(keeper).get_gold(), 170);
    assert!(world.chars.get(world.player).carrying.is_empty());
    assert_eq!(world.chars.get(keeper).is_carrying_n(), 2);
    for id in swords {
        assert_eq!(world.objs.get(id).carried_by, Some(keeper));
    }
}

#[test]
fn shop_can_buy_low_value_items_for_zero_coins() {
    let (mut world, keeper, stock) = shop_world_with_two_swords();
    world.db.shop_index[0].type_ = vec![
        crate::shops::ShopBuyData {
            type_: ItemType::Weapon as i32,
            keywords: Rc::from(""),
        },
        crate::shops::ShopBuyData {
            type_: NOTHING as i32,
            keywords: Rc::from(""),
        },
    ];
    world.command("buy 2 sword");
    assert_eq!(world.chars.get(world.player).get_gold(), 360);
    for &id in &stock {
        world.objs.get_mut(id).set_obj_cost(1);
    }
    world.chars.get_mut(keeper).set_gold(0);
    let quote = world.command("value sword");
    assert!(quote.contains("I'll give you 0 gold coins"), "{quote:?}");
    assert_eq!(world.chars.get(world.player).is_carrying_n(), 2);
    let output = world.command("sell 2 sword");
    assert!(output.contains("You get 0 coins"), "{output:?}");
    assert!(
        output.contains("The shopkeeper now has a sword (x 2)"),
        "{output:?}"
    );
    assert_eq!(world.chars.get(world.player).get_gold(), 360);
    assert_eq!(world.chars.get(keeper).get_gold(), 0);
    assert!(world.chars.get(world.player).carrying.is_empty());
    assert_eq!(world.chars.get(keeper).is_carrying_n(), 2);
    for id in stock {
        assert_eq!(world.objs.get(id).carried_by, Some(keeper));
    }
}

#[test]
fn shop_prices_reflect_charisma_and_cap_buyback_at_purchase_price() {
    for (keeper_cha, player_cha, sell_factor, purchase_price, sale_price) in [
        (15, 15, 0.5, 700, 350),
        (15, 8, 1.0, 770, 630),
        (8, 15, 1.0, 630, 630),
    ] {
        let (mut world, keeper, stock) = shop_world_with_two_swords();
        world.chars.get_mut(world.player).set_cha(player_cha);
        world.chars.get_mut(world.player).set_gold(2_000);
        world.chars.get_mut(keeper).set_cha(keeper_cha);
        world.chars.get_mut(keeper).set_gold(1_000);
        world.db.shop_index[0].profit_sell = sell_factor;
        world.db.shop_index[0].type_ = vec![
            crate::shops::ShopBuyData {
                type_: ItemType::Weapon as i32,
                keywords: Rc::from(""),
            },
            crate::shops::ShopBuyData {
                type_: NOTHING as i32,
                keywords: Rc::from(""),
            },
        ];
        for id in stock {
            world.objs.get_mut(id).set_obj_cost(700);
        }
        let listing = world.command("list");
        let listed = listing
            .lines()
            .find(|line| line.contains("a training sword"))
            .expect("sword listing");
        assert_eq!(
            listed
                .split_whitespace()
                .last()
                .unwrap()
                .parse::<i32>()
                .unwrap(),
            purchase_price
        );
        let output = world.command("buy sword");
        assert!(
            output.contains(&format!("That will be {purchase_price} coins")),
            "{output:?}"
        );
        let item = world.chars.get(world.player).carrying[0];
        assert_eq!(
            world.chars.get(world.player).get_gold(),
            2_000 - purchase_price
        );
        assert_eq!(world.chars.get(keeper).get_gold(), 1_000 + purchase_price);
        let output = world.command("value sword");
        assert!(
            output.contains(&format!("I'll give you {sale_price} gold coins")),
            "{output:?}"
        );
        let output = world.command("sell sword");
        assert!(
            output.contains(&format!("You get {sale_price} coins")),
            "{output:?}"
        );
        assert_eq!(world.objs.get(item).carried_by, Some(keeper));
        assert_eq!(
            world.chars.get(world.player).get_gold(),
            2_000 - purchase_price + sale_price
        );
        assert_eq!(
            world.chars.get(keeper).get_gold(),
            1_000 + purchase_price - sale_price
        );
        assert!(sale_price <= purchase_price);
    }
}

#[test]
fn shop_valuation_respects_trade_rules_and_matches_sale_price() {
    let (mut world, keeper, _) = shop_world_with_two_swords();
    world.command("buy sword");
    let item = world.chars.get(world.player).carrying[0];
    world.db.shop_index[0].type_ = vec![
        crate::shops::ShopBuyData {
            type_: ItemType::Armor as i32,
            keywords: Rc::from(""),
        },
        crate::shops::ShopBuyData {
            type_: NOTHING as i32,
            keywords: Rc::from(""),
        },
    ];

    let rejected = world.command("value sword");
    assert!(rejected.contains("not buying"), "{rejected:?}");
    world.db.shop_index[0].type_[0].type_ = ItemType::Weapon as i32;
    let quote = world.command("value sword");
    assert!(
        quote.contains("I'll give you 35 gold coins for that!"),
        "{quote:?}"
    );
    assert_eq!(world.objs.get(item).carried_by, Some(world.player));
    assert_eq!(world.chars.get(world.player).get_gold(), 430);
    assert_eq!(world.chars.get(keeper).get_gold(), 170);
    assert_eq!(world.chars.get(keeper).is_carrying_n(), 1);

    world.command("sell sword");
    assert_eq!(world.objs.get(item).carried_by, Some(keeper));
    assert_eq!(world.chars.get(world.player).get_gold(), 465);
    assert_eq!(world.chars.get(keeper).get_gold(), 135);
}

#[test]
fn selling_an_accepted_item_transfers_it_and_its_value() {
    let (mut world, keeper, stock) = shop_world_with_two_swords();
    world.db.shop_index[0].type_ = vec![
        crate::shops::ShopBuyData {
            type_: ItemType::Weapon as i32,
            keywords: Rc::from(""),
        },
        crate::shops::ShopBuyData {
            type_: NOTHING as i32,
            keywords: Rc::from(""),
        },
    ];
    world.command("buy sword");
    assert_eq!(world.chars.get(world.player).get_gold(), 430);
    let sold = *world
        .chars
        .get(world.player)
        .carrying
        .first()
        .expect("purchased sword");
    assert!(stock.contains(&sold));

    let output = world.command("sell sword");

    assert!(
        output.contains("The shopkeeper now has a sword."),
        "{output:?}"
    );
    assert_eq!(world.chars.get(world.player).get_gold(), 465);
    assert_eq!(world.chars.get(keeper).get_gold(), 135);
    assert!(world.chars.get(world.player).carrying.is_empty());
    assert_eq!(world.chars.get(world.player).is_carrying_n(), 0);
    assert_eq!(world.chars.get(keeper).is_carrying_n(), 2);
    assert!(world.chars.get(keeper).carrying.contains(&sold));
    assert_eq!(world.objs.get(sold).carried_by, Some(keeper));
}

#[test]
fn shop_rejects_unlisted_item_type_without_changing_stock_or_gold() {
    let (mut world, keeper, stock) = shop_world_with_two_swords();
    world.db.shop_index[0].type_ = vec![
        crate::shops::ShopBuyData {
            type_: ItemType::Armor as i32,
            keywords: Rc::from(""),
        },
        crate::shops::ShopBuyData {
            type_: NOTHING as i32,
            keywords: Rc::from(""),
        },
    ];
    world.command("buy sword");
    let item = *world
        .chars
        .get(world.player)
        .carrying
        .first()
        .expect("purchased sword");
    let player_gold = world.chars.get(world.player).get_gold();
    let keeper_gold = world.chars.get(keeper).get_gold();
    let keeper_stock = world.chars.get(keeper).carrying.clone();

    let output = world.command("sell sword");

    assert!(output.contains("not buying"), "{output:?}");
    assert_eq!(world.chars.get(world.player).get_gold(), player_gold);
    assert_eq!(world.chars.get(keeper).get_gold(), keeper_gold);
    assert_eq!(world.chars.get(world.player).carrying, vec![item]);
    assert_eq!(world.objs.get(item).carried_by, Some(world.player));
    assert_eq!(world.chars.get(keeper).carrying, keeper_stock);
    assert_eq!(
        stock
            .iter()
            .filter(|&&id| world.objs.get(id).carried_by == Some(keeper))
            .count(),
        1
    );
}

#[test]
fn shop_hours_control_purchases_at_opening_and_closing_boundaries() {
    for (hour, expected_message, open) in [
        (7, "Come back later!", false),
        (8, "You now have a training sword", true),
        (12, "You now have a training sword", true),
        (13, "Sorry, we have closed, but come back later.", false),
        (15, "You now have a training sword", true),
        (18, "You now have a training sword", true),
        (19, "Sorry, come back tomorrow.", false),
    ] {
        let (mut world, keeper, stock) = shop_world_with_two_swords();
        let shop = &mut world.db.shop_index[0];
        shop.open1 = 8;
        shop.close1 = 12;
        shop.open2 = 15;
        shop.close2 = 18;
        world.db.time_info.hours = hour;

        let output = world.command("buy sword");

        assert!(output.contains(expected_message), "hour {hour}: {output:?}");
        assert_eq!(
            world.chars.get(world.player).get_gold(),
            if open { 430 } else { 500 },
            "hour {hour}"
        );
        assert_eq!(
            world.chars.get(keeper).get_gold(),
            if open { 170 } else { 100 },
            "hour {hour}"
        );
        assert_eq!(
            world.chars.get(world.player).is_carrying_n(),
            if open { 1 } else { 0 }
        );
        assert_eq!(
            world.chars.get(keeper).is_carrying_n(),
            if open { 1 } else { 2 }
        );
        assert_eq!(
            stock
                .iter()
                .filter(|&&id| world.objs.get(id).carried_by == Some(world.player))
                .count(),
            if open { 1 } else { 0 }
        );
    }
}

#[test]
fn peaceful_room_prevents_an_attack() {
    let mut world = TestWorld::new();
    world.db.world[0].room_flags.insert(RoomFlags::PEACEFUL);
    let guard = *world.db.world[0]
        .peoples
        .iter()
        .find(|&&id| world.chars.get(id).is_npc())
        .expect("guard in the starting room");
    world.chars.get_mut(guard).set_max_hit(1_000);
    world.chars.get_mut(guard).set_hit(1_000);

    let output = world.command("hit guard");

    assert!(output.contains("peaceful, easy feeling"), "{output:?}");
    assert_eq!(world.chars.get(guard).get_hit(), 1_000);
    assert_eq!(world.chars.get(world.player).get_hit(), 100);
    assert_eq!(world.chars.get(world.player).fighting_id(), None);
    assert_eq!(world.chars.get(guard).fighting_id(), None);
    assert_eq!(world.chars.get(world.player).get_pos(), Position::Standing);
    assert_eq!(world.chars.get(guard).get_pos(), Position::Standing);
    assert!(world.db.combat_list.is_empty());
}

#[test]
fn fleeing_ends_combat_after_the_next_pulse() {
    let mut world = TestWorld::new();
    for exit in &mut world.db.world[0].dir_option {
        *exit = Some(exit_to(1));
    }
    let guard = *world.db.world[0]
        .peoples
        .iter()
        .find(|&&id| world.chars.get(id).is_npc())
        .expect("guard in the starting room");
    world.chars.get_mut(guard).set_max_hit(1_000);
    world.chars.get_mut(guard).set_hit(1_000);
    world.command("hit guard");
    assert_eq!(world.chars.get(guard).fighting_id(), Some(world.player));

    let output = world.command("flee");
    assert!(output.contains("You flee head over heels."), "{output:?}");
    assert_eq!(world.chars.get(world.player).in_room(), 1);
    assert_eq!(world.chars.get(guard).in_room(), 0);
    assert_eq!(world.chars.get(world.player).fighting_id(), None);
    assert_eq!(world.chars.get(world.player).get_pos(), Position::Standing);
    assert!(!world.db.combat_list.contains(&world.player));
    assert_eq!(world.chars.get(guard).fighting_id(), Some(world.player));

    world.game.perform_violence(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
    );
    assert_eq!(world.chars.get(guard).fighting_id(), None);
    assert_eq!(world.chars.get(guard).get_pos(), Position::Standing);
    assert!(world.db.combat_list.is_empty());
}

#[test]
fn speech_reaches_only_players_in_the_same_room() {
    let mut world = TestWorld::new();
    let (bob, bob_desc) = add_player(&mut world, "Bob", 0);
    let (_, carol_desc) = add_player(&mut world, "Carol", 1);
    let output = world.command("say Hello, Bob!");
    assert!(output.contains("You say, 'Hello, Bob!'"), "{output:?}");
    let bob_output = String::from_utf8_lossy(&world.game.descriptors.get(bob_desc).output);
    assert!(
        bob_output.contains("Alice says, 'Hello, Bob!'"),
        "{bob_output:?}"
    );
    assert!(world.game.descriptors.get(carol_desc).output.is_empty());

    world.game.descriptors.get_mut(bob_desc).output.clear();
    command_interpreter(
        &mut world.game,
        &mut world.db,
        &mut world.chars,
        &mut world.texts,
        &mut world.objs,
        bob,
        "north",
    );
    assert_eq!(world.chars.get(bob).in_room(), 1);
    world.game.descriptors.get_mut(bob_desc).output.clear();
    world.game.descriptors.get_mut(carol_desc).output.clear();
    let output = world.command("say Is anyone here?");
    assert!(output.contains("You say, 'Is anyone here?'"), "{output:?}");
    assert!(world.game.descriptors.get(bob_desc).output.is_empty());
    assert!(world.game.descriptors.get(carol_desc).output.is_empty());

    world
        .game
        .descriptors
        .get_mut(world.descriptor)
        .output
        .clear();
    command_interpreter(
        &mut world.game,
        &mut world.db,
        &mut world.chars,
        &mut world.texts,
        &mut world.objs,
        bob,
        "say Hello, Carol!",
    );
    let carol_output = String::from_utf8_lossy(&world.game.descriptors.get(carol_desc).output);
    assert!(
        carol_output.contains("Bob says, 'Hello, Carol!'"),
        "{carol_output:?}"
    );
    assert!(world
        .game
        .descriptors
        .get(world.descriptor)
        .output
        .is_empty());
}

#[test]
fn speech_preserves_escaped_dollar_codes_as_text() {
    let mut world = TestWorld::new();
    let (_, bob_desc) = add_player(&mut world, "Bob", 0);
    // Network input processing doubles each dollar before command interpretation.
    let output = world.command("say price $$5 and code $$n");
    assert!(
        output.contains("You say, 'price $5 and code $n'"),
        "{output:?}"
    );
    let bob_output = String::from_utf8_lossy(&world.game.descriptors.get(bob_desc).output);
    assert!(
        bob_output.contains("Alice says, 'price $5 and code $n'"),
        "{bob_output:?}"
    );
}

#[test]
fn empty_speech_prompts_without_broadcasting() {
    let mut world = TestWorld::new();
    let (_, bob_desc) = add_player(&mut world, "Bob", 0);
    for input in ["say", "say   "] {
        let output = world.command(input);
        assert!(output.contains("WHAT do you want to say"), "{output:?}");
        assert!(world.game.descriptors.get(bob_desc).output.is_empty());
    }
}

#[test]
fn no_repeat_changes_speaker_confirmation_not_delivery() {
    let mut world = TestWorld::new();
    let (_, bob_desc) = add_player(&mut world, "Bob", 0);
    world
        .chars
        .get_mut(world.player)
        .set_prf_flags_bits(PrefFlags::NOREPEAT);
    let output = world.command("say Hello, Bob!");
    assert!(output.contains("Okay."), "{output:?}");
    assert!(!output.contains("Hello, Bob!"), "{output:?}");
    let bob_output = String::from_utf8_lossy(&world.game.descriptors.get(bob_desc).output);
    assert!(
        bob_output.contains("Alice says, 'Hello, Bob!'"),
        "{bob_output:?}"
    );
}

#[test]
fn sleeping_player_does_not_receive_ordinary_speech() {
    let mut world = TestWorld::new();
    let (bob, bob_desc) = add_player(&mut world, "Bob", 0);
    world.chars.get_mut(bob).set_pos(Position::Sleeping);
    let output = world.command("say Are you awake?");
    assert!(output.contains("Are you awake?"), "{output:?}");
    assert!(world.game.descriptors.get(bob_desc).output.is_empty());
    world.chars.get_mut(bob).set_pos(Position::Standing);
    world.command("say Welcome back!");
    let output = String::from_utf8_lossy(&world.game.descriptors.get(bob_desc).output);
    assert!(output.contains("Alice says, 'Welcome back!'"), "{output:?}");
    assert!(!output.contains("Are you awake?"), "{output:?}");
}

#[test]
fn whisper_delivers_content_only_to_recipient() {
    let mut world = TestWorld::new();
    let (_, bob_desc) = add_player(&mut world, "Bob", 0);
    let (_, carol_desc) = add_player(&mut world, "Carol", 0);
    let (_, dave_desc) = add_player(&mut world, "Dave", 1);
    let output = world.command("whisper bob secret words");
    assert!(
        output.contains("You whisper to Bob, 'secret words'"),
        "{output:?}"
    );
    let bob_output = String::from_utf8_lossy(&world.game.descriptors.get(bob_desc).output);
    assert!(
        bob_output.contains("Alice whispers to you, 'secret words'"),
        "{bob_output:?}"
    );
    let carol_output = String::from_utf8_lossy(&world.game.descriptors.get(carol_desc).output);
    assert!(
        carol_output.contains("Alice whispers something to Bob"),
        "{carol_output:?}"
    );
    assert!(!carol_output.contains("secret words"));
    assert!(world.game.descriptors.get(dave_desc).output.is_empty());
}

#[test]
fn whisper_preserves_escaped_dollar_codes_for_both_players() {
    let mut world = TestWorld::new();
    let (_, bob_desc) = add_player(&mut world, "Bob", 0);
    // Network input processing doubles dollars before command interpretation.
    let output = world.command("whisper bob price $$5 and code $$n");
    assert!(
        output.contains("You whisper to Bob, 'price $5 and code $n'"),
        "{output:?}"
    );
    let bob_output = String::from_utf8_lossy(&world.game.descriptors.get(bob_desc).output);
    assert!(
        bob_output.contains("Alice whispers to you, 'price $5 and code $n'"),
        "{bob_output:?}"
    );
}

#[test]
fn whisper_to_absent_or_self_is_rejected_privately() {
    let mut world = TestWorld::new();
    let (_, bob_desc) = add_player(&mut world, "Bob", 0);
    let (_, carol_desc) = add_player(&mut world, "Carol", 1);
    let output = world.command("whisper carol hidden words");
    assert!(!output.contains("hidden words"), "{output:?}");
    assert!(output.contains("No-one by that name here"), "{output:?}");
    assert!(world.game.descriptors.get(bob_desc).output.is_empty());
    assert!(world.game.descriptors.get(carol_desc).output.is_empty());
    let output = world.command("whisper alice another secret");
    assert!(output.contains("your ear"), "{output:?}");
    assert!(!output.contains("another secret"), "{output:?}");
    assert!(world.game.descriptors.get(bob_desc).output.is_empty());
    assert!(world.game.descriptors.get(carol_desc).output.is_empty());
}

#[test]
fn give_transfers_item_only_to_player_in_same_room() {
    let mut world = TestWorld::new();
    let (bob, bob_desc) = add_player(&mut world, "Bob", 1);
    assert!(world.command("get key").contains("You get a brass key"));
    let output = world.command("give key bob");
    assert!(!output.is_empty());
    assert_eq!(world.objs.get(world.key).carried_by, Some(world.player));
    assert!(world.chars.get(world.player).carrying.contains(&world.key));
    assert!(world.chars.get(bob).carrying.is_empty());
    assert!(world.game.descriptors.get(bob_desc).output.is_empty());

    command_interpreter(
        &mut world.game,
        &mut world.db,
        &mut world.chars,
        &mut world.texts,
        &mut world.objs,
        bob,
        "south",
    );
    assert_eq!(world.chars.get(bob).in_room(), 0);
    world.game.descriptors.get_mut(bob_desc).output.clear();
    world.command("give key bob");
    assert!(!world.chars.get(world.player).carrying.contains(&world.key));
    assert!(world.chars.get(bob).carrying.contains(&world.key));
    assert_eq!(world.objs.get(world.key).carried_by, Some(bob));
    assert_eq!(
        (
            world.chars.get(world.player).is_carrying_n(),
            world.chars.get(world.player).is_carrying_w()
        ),
        (0, 0)
    );
    assert_eq!(
        (
            world.chars.get(bob).is_carrying_n(),
            world.chars.get(bob).is_carrying_w()
        ),
        (1, 1)
    );
    let bob_output = String::from_utf8_lossy(&world.game.descriptors.get(bob_desc).output);
    assert!(
        bob_output.contains("gives you a brass key"),
        "{bob_output:?}"
    );
}

#[test]
fn give_respects_recipient_item_capacity() {
    let mut world = TestWorld::new();
    let (bob, bob_desc) = add_player(&mut world, "Bob", 0);
    let capacity = world.chars.get(bob).can_carry_n() as usize;
    for _ in 0..capacity {
        let object = world.objs.push(ObjData::default());
        crate::handler::obj_to_char(world.objs.get_mut(object), world.chars.get_mut(bob));
    }
    assert_eq!(world.chars.get(bob).carrying.len(), capacity);
    world.command("get key");
    world.game.descriptors.get_mut(bob_desc).output.clear();
    let output = world.command("give key bob");
    assert!(output.contains("hands full"), "{output:?}");
    assert_eq!(world.objs.get(world.key).carried_by, Some(world.player));
    assert_eq!(world.chars.get(world.player).carrying, vec![world.key]);
    assert_eq!(world.chars.get(bob).carrying.len(), capacity);
    assert_eq!(world.chars.get(bob).is_carrying_n() as usize, capacity);
    assert!(world.game.descriptors.get(bob_desc).output.is_empty());

    let removed = world.chars.get(bob).carrying[0];
    crate::handler::obj_from_char(&mut world.chars, world.objs.get_mut(removed));
    world.command("give key bob");
    assert_eq!(world.objs.get(world.key).carried_by, Some(bob));
    assert!(world.chars.get(world.player).carrying.is_empty());
    assert_eq!(world.chars.get(bob).carrying.len(), capacity);
    assert_eq!(world.chars.get(bob).is_carrying_n() as usize, capacity);
    assert_eq!(world.chars.get(bob).is_carrying_w(), 1);
}

#[test]
fn give_respects_recipient_weight_limit() {
    let mut world = TestWorld::new();
    let (bob, bob_desc) = add_player(&mut world, "Bob", 0);
    let limit = world.chars.get(bob).can_carry_w() as i32;
    assert!(limit > 1);
    let load = world.objs.push(ObjData::default());
    world.objs.get_mut(load).set_obj_weight(limit);
    crate::handler::obj_to_char(world.objs.get_mut(load), world.chars.get_mut(bob));
    world.command("get key");
    world.game.descriptors.get_mut(bob_desc).output.clear();
    let output = world.command("give key bob");
    assert!(
        output.contains("can't carry that much weight"),
        "{output:?}"
    );
    assert_eq!(world.objs.get(world.key).carried_by, Some(world.player));
    assert_eq!(world.chars.get(world.player).carrying, vec![world.key]);
    assert_eq!(world.chars.get(bob).carrying, vec![load]);
    assert_eq!(world.chars.get(bob).is_carrying_w(), limit);
    assert!(world.game.descriptors.get(bob_desc).output.is_empty());

    crate::handler::obj_from_char(&mut world.chars, world.objs.get_mut(load));
    world.objs.get_mut(load).set_obj_weight(limit - 1);
    crate::handler::obj_to_char(world.objs.get_mut(load), world.chars.get_mut(bob));
    world.command("give key bob");
    assert_eq!(world.objs.get(world.key).carried_by, Some(bob));
    assert!(world.chars.get(world.player).carrying.is_empty());
    assert!(world.chars.get(bob).carrying.contains(&world.key));
    assert_eq!(
        (
            world.chars.get(bob).is_carrying_n(),
            world.chars.get(bob).is_carrying_w()
        ),
        (2, limit)
    );
}

#[test]
fn loaded_container_counts_toward_recipient_weight_limit() {
    let mut world = TestWorld::new();
    let (bob, bob_desc) = add_player(&mut world, "Bob", 0);
    let limit = world.chars.get(bob).can_carry_w() as i32;
    assert!(limit > 5);
    let mut load = ObjData::default();
    load.set_obj_weight(limit - 5);
    let load = world.objs.push(load);
    crate::handler::obj_to_char(world.objs.get_mut(load), world.chars.get_mut(bob));
    let mut bag = ObjData {
        name: Rc::from("canvas bag"),
        short_description: Rc::from("a canvas bag"),
        ..ObjData::default()
    };
    bag.set_obj_type(ItemType::Container);
    bag.set_obj_wear(WearFlags::TAKE);
    bag.set_obj_weight(5);
    bag.set_obj_val(0, 20);
    let bag = world.objs.push(bag);
    world.db.obj_to_room(world.objs.get_mut(bag), 0);
    for command in ["get bag", "get key", "put key bag"] {
        world.command(command);
    }
    assert_eq!(world.objs.get(bag).get_obj_weight(), 6);
    world.game.descriptors.get_mut(bob_desc).output.clear();

    let output = world.command("give bag bob");

    assert!(
        output.contains("can't carry that much weight"),
        "{output:?}"
    );
    assert_eq!(world.objs.get(bag).carried_by, Some(world.player));
    assert_eq!(world.objs.get(world.key).in_obj, Some(bag));
    assert_eq!(world.chars.get(world.player).is_carrying_w(), 6);
    assert_eq!(world.chars.get(bob).is_carrying_w(), limit - 5);
    assert!(world.game.descriptors.get(bob_desc).output.is_empty());

    world.command("get key bag");
    let output = world.command("give bag bob");
    assert!(output.contains("You give a canvas bag"), "{output:?}");
    assert_eq!(world.objs.get(bag).carried_by, Some(bob));
    assert_eq!(world.chars.get(bob).is_carrying_w(), limit);
    assert_eq!(world.objs.get(world.key).carried_by, Some(world.player));
    assert_eq!(world.chars.get(world.player).is_carrying_w(), 1);
}

#[test]
fn cannot_give_non_droppable_item() {
    let mut world = TestWorld::new();
    let (bob, bob_desc) = add_player(&mut world, "Bob", 0);
    world
        .objs
        .get_mut(world.key)
        .set_obj_extra_bit(ExtraFlags::NODROP);
    world.command("get key");
    world.game.descriptors.get_mut(bob_desc).output.clear();
    let output = world.command("give key bob");
    assert!(output.contains("can't let go"), "{output:?}");
    assert_eq!(world.objs.get(world.key).carried_by, Some(world.player));
    assert_eq!(world.chars.get(world.player).carrying, vec![world.key]);
    assert_eq!(
        (
            world.chars.get(world.player).is_carrying_n(),
            world.chars.get(world.player).is_carrying_w()
        ),
        (1, 1)
    );
    assert!(world.chars.get(bob).carrying.is_empty());
    assert_eq!(
        (
            world.chars.get(bob).is_carrying_n(),
            world.chars.get(bob).is_carrying_w()
        ),
        (0, 0)
    );
    assert!(world.game.descriptors.get(bob_desc).output.is_empty());
}

#[test]
fn giving_gold_updates_balances_and_rejects_insufficient_funds() {
    let mut world = TestWorld::new();
    let (bob, bob_desc) = add_player(&mut world, "Bob", 0);
    world.chars.get_mut(world.player).set_gold(25);
    world.chars.get_mut(bob).set_gold(7);
    world.command("give 10 coins bob");
    assert_eq!(
        (
            world.chars.get(world.player).get_gold(),
            world.chars.get(bob).get_gold()
        ),
        (15, 17)
    );
    let output = String::from_utf8_lossy(&world.game.descriptors.get(bob_desc).output);
    assert!(output.contains("gives you 10 gold coins"), "{output:?}");
    world.game.descriptors.get_mut(bob_desc).output.clear();
    let output = world.command("give 16 coins bob");
    assert!(output.contains("don't have that many coins"), "{output:?}");
    assert_eq!(
        (
            world.chars.get(world.player).get_gold(),
            world.chars.get(bob).get_gold()
        ),
        (15, 17)
    );
    assert!(world.game.descriptors.get(bob_desc).output.is_empty());
}

#[test]
fn giving_nonpositive_gold_does_not_change_balances() {
    let mut world = TestWorld::new();
    let (bob, bob_desc) = add_player(&mut world, "Bob", 0);
    world.chars.get_mut(world.player).set_gold(25);
    world.chars.get_mut(bob).set_gold(7);
    for amount in [0, -1, -25] {
        let output = world.command(&format!("give {amount} coins bob"));
        assert!(
            output.contains("jolly funny"),
            "amount {amount}: {output:?}"
        );
        assert_eq!(
            (
                world.chars.get(world.player).get_gold(),
                world.chars.get(bob).get_gold()
            ),
            (25, 7)
        );
        assert!(world.game.descriptors.get(bob_desc).output.is_empty());
    }
}

#[test]
fn exits_lists_open_directions_without_panicking() {
    let mut world = TestWorld::new();
    let output = world.command("exits");
    assert!(output.contains("Obvious exits:"), "{output:?}");
    assert!(output.contains("north - North room"), "{output:?}");
    assert!(!output.contains(" None."), "{output:?}");
    world.db.world[0].dir_option[0]
        .as_mut()
        .unwrap()
        .exit_info
        .insert(ExitFlags::CLOSED);
    let output = world.command("exits");
    assert!(output.contains("None."), "{output:?}");
    assert!(!output.contains("North room"), "{output:?}");
}

#[test]
fn exits_lists_all_six_directions_and_omits_closed_ones() {
    let mut world = TestWorld::new();
    for exit in &mut world.db.world[0].dir_option {
        *exit = Some(exit_to(1));
    }
    let output = world.command("exits");
    for name in ["north", "east", "south", "west", "up", "down"] {
        assert!(
            output.contains(&format!("{name} - North room")),
            "{output:?}"
        );
    }
    world.db.world[0].dir_option[5]
        .as_mut()
        .unwrap()
        .exit_info
        .insert(ExitFlags::CLOSED);
    let output = world.command("exits");
    assert!(!output.contains("down -"), "{output:?}");
    assert!(output.contains("up - North room"), "{output:?}");
}

#[test]
fn blinded_player_cannot_see_exits() {
    let mut world = TestWorld::new();
    world
        .chars
        .get_mut(world.player)
        .set_aff_flags_bits(AffectFlags::BLIND);
    let output = world.command("exits");
    assert!(output.contains("blind"), "{output:?}");
    assert!(!output.contains("Obvious exits"), "{output:?}");
    assert!(!output.contains("North room"), "{output:?}");
    assert_eq!(world.chars.get(world.player).in_room(), 0);
}

#[test]
fn exits_hide_dark_destination_without_infravision() {
    let mut world = TestWorld::new();
    world.db.world[1].light = 0;
    world.db.world[1].room_flags.insert(RoomFlags::DARK);
    let output = world.command("exits");
    assert!(output.contains("north - Too dark to tell."), "{output:?}");
    assert!(!output.contains("North room"), "{output:?}");
    world
        .chars
        .get_mut(world.player)
        .set_aff_flags_bits(AffectFlags::INFRAVISION);
    let output = world.command("exits");
    assert!(output.contains("north - North room"), "{output:?}");
    assert!(!output.contains("Too dark to tell"), "{output:?}");
}

#[test]
fn autosave_counter_advances_once_per_minute_pulse() {
    let mut world = TestWorld::new();
    world.game.heartbeat(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
        1,
    );
    assert_eq!(world.game.mins_since_crashsave, 0);
    world.game.heartbeat(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
        PULSE_AUTOSAVE,
    );
    assert_eq!(world.game.mins_since_crashsave, 1);
    world.game.heartbeat(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
        PULSE_AUTOSAVE + 1,
    );
    assert_eq!(world.game.mins_since_crashsave, 1);
}

#[test]
fn movement_changes_room_and_reports_blocked_exit() {
    let mut world = TestWorld::new();
    let output = world.command("north");
    assert_eq!(world.chars.get(world.player).in_room(), 1);
    assert!(!world.db.world[0].peoples.contains(&world.player));
    assert!(world.db.world[1].peoples.contains(&world.player));
    assert!(output.contains("North room"), "{output:?}");
    let output = world.command("north");
    assert_eq!(world.chars.get(world.player).in_room(), 1);
    assert!(output.contains("cannot go that way"), "{output:?}");
}

#[test]
fn locked_door_requires_key_and_updates_both_sides() {
    let mut world = TestWorld::new();
    register_rent_prototypes(&mut world);
    for (room, direction) in [(0, 0), (1, 2)] {
        let exit = world.db.world[room].dir_option[direction].as_mut().unwrap();
        exit.keyword = Rc::from("gate");
        exit.key = 1000;
        exit.exit_info = ExitFlags::ISDOOR | ExitFlags::CLOSED | ExitFlags::LOCKED;
    }
    let output = world.command("north");
    assert_eq!(world.chars.get(world.player).in_room(), 0);
    assert!(!output.is_empty());
    let output = world.command("unlock gate");
    assert!(output.contains("proper key"), "{output:?}");
    for (room, direction) in [(0, 0), (1, 2)] {
        assert!(world.db.world[room].dir_option[direction]
            .as_ref()
            .unwrap()
            .exit_info
            .contains(ExitFlags::LOCKED));
    }
    world.command("get key");
    world.command("unlock gate");
    world.command("open gate");
    for (room, direction) in [(0, 0), (1, 2)] {
        let flags = world.db.world[room].dir_option[direction]
            .as_ref()
            .unwrap()
            .exit_info;
        assert!(!flags.intersects(ExitFlags::CLOSED | ExitFlags::LOCKED));
    }
    world.command("north");
    assert_eq!(world.chars.get(world.player).in_room(), 1);
    world.command("close gate");
    world.command("lock gate");
    for (room, direction) in [(0, 0), (1, 2)] {
        let flags = world.db.world[room].dir_option[direction]
            .as_ref()
            .unwrap()
            .exit_info;
        assert!(flags.contains(ExitFlags::CLOSED | ExitFlags::LOCKED));
    }
    world.command("south");
    assert_eq!(world.chars.get(world.player).in_room(), 1);
}

#[test]
fn numbered_item_names_select_the_matching_room_and_inventory_objects() {
    let mut world = TestWorld::new();
    let mut iron_key = ObjData {
        item_number: -1,
        name: Rc::from("iron key"),
        short_description: Rc::from("an iron key"),
        ..ObjData::default()
    };
    iron_key.set_obj_type(ItemType::Key);
    iron_key.set_obj_wear(WearFlags::TAKE);
    iron_key.set_obj_weight(2);
    let iron_key = world.objs.push(iron_key);
    world.db.obj_to_room(world.objs.get_mut(iron_key), 0);
    let output = world.command("get 2.key");
    assert!(output.contains("You get an iron key"), "{output:?}");
    assert_eq!(world.objs.get(iron_key).carried_by, Some(world.player));
    assert_eq!(world.objs.get(world.key).in_room(), 0);
    let output = world.command("get key");
    assert!(output.contains("You get a brass key"), "{output:?}");
    assert_eq!(world.objs.get(world.key).carried_by, Some(world.player));
    let output = world.command("drop 2.key");
    assert!(output.contains("You drop a brass key"), "{output:?}");
    assert_eq!(world.objs.get(world.key).in_room(), 0);
    assert_eq!(world.objs.get(world.key).carried_by, None);
    assert_eq!(world.objs.get(iron_key).carried_by, Some(world.player));
    assert_eq!(
        (
            world.chars.get(world.player).is_carrying_n(),
            world.chars.get(world.player).is_carrying_w()
        ),
        (1, 2)
    );
}

#[test]
fn get_move_and_drop_transfer_the_key() {
    let mut world = TestWorld::new();
    let output = world.command("get key");
    assert!(output.contains("You get a brass key"), "{output:?}");
    assert!(world.chars.get(world.player).carrying.contains(&world.key));
    assert!(!world.db.world[0].contents.contains(&world.key));
    assert_eq!(world.objs.get(world.key).carried_by, Some(world.player));
    world.command("north");
    let output = world.command("drop key");
    assert!(output.contains("You drop a brass key"), "{output:?}");
    assert!(!world.chars.get(world.player).carrying.contains(&world.key));
    assert!(world.db.world[1].contents.contains(&world.key));
    assert_eq!(world.objs.get(world.key).in_room(), 1);
    assert_eq!(world.objs.get(world.key).carried_by, None);
}

#[test]
fn new_characters_receive_distinct_ids_that_survive_reload() {
    let mut world = TestWorld::new();
    let (temp, file) = TempPlayerFile::new();
    world.db.player_fl = Some(file);
    let first = world.player;
    let (second, _) = add_player(&mut world, "Bob", 0);
    for (name, id) in [("Alice", first), ("Bob", second)] {
        let position = world.db.create_entry(name);
        world.chars.get_mut(id).set_pfilepos(position as i32);
        world.db.init_char(&mut world.chars, &mut world.texts, id);
        save_char(
            &mut world.game.descriptors,
            &mut world.db,
            &mut world.chars,
            &mut world.texts,
            &mut world.objs,
            id,
        );
    }
    let ids = (
        world.chars.get(first).get_idnum(),
        world.chars.get(second).get_idnum(),
    );
    assert!(ids.0 > 0);
    assert!(ids.1 > ids.0);
    drop(world.db.player_fl.take());
    let mut reloaded = DB::new(&mut world.texts);
    reloaded.player_fl = Some(
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(&temp.0)
            .unwrap(),
    );
    reloaded.create_entry("Alice");
    reloaded.create_entry("Bob");
    for (name, expected) in [("Alice", ids.0), ("Bob", ids.1)] {
        let mut record = CharFileU::default();
        assert!(reloaded.load_char(name, &mut record).is_some());
        let mut player = CharData::default();
        store_to_char(&mut world.texts, &record, &mut player);
        assert_eq!(player.get_idnum(), expected);
    }
}

#[test]
fn switched_player_is_saved_when_connection_closes() {
    let mut world = TestWorld::new();
    let (temp, file) = TempPlayerFile::new();
    world.db.player_fl = Some(file);
    world
        .game
        .descriptors
        .get_mut(world.descriptor)
        .set_state(ConState::ConPlaying);
    world.chars.get_mut(world.player).pfilepos = 0;
    world.chars.get_mut(world.player).set_level(LVL_IMPL);
    world
        .chars
        .get_mut(world.player)
        .set_title(Some(Rc::from("Keeper of the Gate")));
    let guard = *world.db.world[0]
        .peoples
        .iter()
        .find(|&&id| world.chars.get(id).is_npc())
        .unwrap();
    world.command("switch guard");
    let descriptor = world.game.descriptors.get(world.descriptor);
    assert_eq!(descriptor.character, Some(guard));
    assert_eq!(descriptor.original, Some(world.player));
    world.game.close_socket(
        &mut world.chars,
        &mut world.db,
        &mut world.texts,
        &mut world.objs,
        world.descriptor,
    );
    assert!(world.chars.get(world.player).desc.is_none());
    assert!(world.chars.get(guard).desc.is_none());
    let mut db = DB::new(&mut world.texts);
    db.player_fl = Some(
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(&temp.0)
            .unwrap(),
    );
    db.create_entry("Alice");
    let mut record = CharFileU::default();
    assert_eq!(db.load_char("alice", &mut record), Some(0));
    let mut restored = CharData::default();
    store_to_char(&mut world.texts, &record, &mut restored);
    assert_eq!(restored.get_title().as_ref(), "Keeper of the Gate");
}

#[test]
fn player_record_survives_save_and_reload() {
    let mut world = TestWorld::new();
    let (temp, file) = TempPlayerFile::new();
    world.db.player_fl = Some(file);
    assert_eq!(world.db.create_entry("Alice"), 0);
    {
        let player = world.chars.get_mut(world.player);
        player.pfilepos = 0;
        player.set_gold(137);
        player.set_exp(2468);
        player.set_passwd([42; 16]);
    }
    save_char(
        &mut world.game.descriptors,
        &mut world.db,
        &mut world.chars,
        &mut world.texts,
        &mut world.objs,
        world.player,
    );
    drop(world.db.player_fl.take());
    let mut reloaded_db = DB::new(&mut world.texts);
    reloaded_db.player_fl = Some(
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(&temp.0)
            .expect("reopen isolated player file"),
    );
    assert_eq!(reloaded_db.create_entry("Alice"), 0);
    let mut record = CharFileU::default();
    assert_eq!(reloaded_db.load_char("alice", &mut record), Some(0));
    let mut restored = CharData::default();
    store_to_char(&mut world.texts, &record, &mut restored);
    assert_eq!(restored.get_name().as_ref(), "Alice");
    assert_eq!(restored.get_gold(), 137);
    assert_eq!(restored.get_exp(), 2468);
    assert_eq!(restored.get_passwd(), [42; 16]);
    assert_eq!(restored.get_level(), 10);
}

/// The production rent routines use relative paths. Run them in a child process
/// so changing its working directory cannot affect other tests or player files.
#[test]
fn inventory_and_equipment_survive_crash_save_and_reload() {
    run_isolated_rent_test("basic");
}

#[test]
fn nested_container_survives_crash_save_and_reload() {
    run_isolated_rent_test("nested");
}

#[test]
fn paid_rent_restores_items_and_charges_once() {
    run_isolated_rent_test("rent");
}

#[test]
fn return_before_one_day_does_not_charge_rent() {
    run_isolated_rent_test("short_rent");
}

#[test]
fn return_after_one_day_charges_one_day_of_rent() {
    run_isolated_rent_test("one_day_rent");
}

#[test]
fn rent_paid_from_gold_does_not_change_bank_balance() {
    run_isolated_rent_test("cash_only_rent");
}

#[test]
fn exact_rent_balance_restores_items() {
    run_isolated_rent_test("exact_rent");
}

#[test]
fn unpaid_rent_discards_items_without_charging() {
    run_isolated_rent_test("unpaid");
}

#[test]
fn rented_container_and_contents_survive_reload() {
    run_isolated_rent_test("rented_container");
}

#[test]
fn rented_nested_containers_preserve_contents() {
    run_isolated_rent_test("rented_nested");
}

#[test]
fn unrentable_nested_item_is_removed_without_losing_other_items() {
    run_isolated_rent_test("rented_nested_key");
}

#[test]
fn occupied_equipment_slot_moves_restored_item_to_inventory() {
    run_isolated_rent_test("occupied_slot");
}

#[test]
fn saved_weapon_in_hold_slot_restores_only_for_warriors() {
    run_isolated_rent_test("held_weapon_class");
}

#[test]
fn class_restricted_saved_equipment_restores_to_inventory() {
    run_isolated_rent_test("class_restricted_equipment");
}

#[test]
fn item_that_no_longer_fits_is_restored_to_inventory() {
    run_isolated_rent_test("changed_wear_flags");
}

#[test]
fn removed_equipment_prototype_does_not_block_other_items() {
    run_isolated_rent_test("removed_equipment");
}

#[test]
fn identical_inventory_items_keep_distinct_saved_properties() {
    run_isolated_rent_test("identical_inventory");
}

#[test]
fn shop_sale_stops_at_requested_quantity_or_keeper_funds() {
    run_isolated_rent_test("shop_sale_limits");
}

#[test]
fn idle_player_is_saved_and_moved_to_void_after_combat_cleanup() {
    run_isolated_rent_test("idle_void");
}

#[test]
fn database_cleanup_handles_mobile_prototype_effects() {
    run_isolated_rent_test("cleanup_effects");
}

#[test]
fn missing_rent_file_leaves_player_unchanged() {
    run_isolated_rent_test("missing");
}

#[test]
fn world_line_reader_skips_blank_and_comment_lines_and_reports_eof() {
    let (_temp, mut file) = TempPlayerFile::new();
    write!(file, "* comment\n\n\r\nentry\n* trailing comment\n").unwrap();
    file.rewind().unwrap();
    let mut reader = BufReader::new(file);
    let mut line = String::new();
    assert_eq!(crate::util::get_line(&mut reader, &mut line), 4);
    assert_eq!(line, "entry");
    assert_eq!(crate::util::get_line(&mut reader, &mut line), 0);
    assert_eq!(line, "entry");
    assert_eq!(crate::util::get_line(&mut reader, &mut line), 0);
}

#[test]
fn world_string_reader_preserves_multiline_and_empty_strings() {
    let (_temp, mut file) = TempPlayerFile::new();
    write!(file, "first line\nsecond line~\n~\n").unwrap();
    file.rewind().unwrap();
    let mut reader = BufReader::new(file);
    assert_eq!(
        crate::db::fread_string(&mut reader, "fixture"),
        "first line\nsecond line"
    );
    assert_eq!(crate::db::fread_string(&mut reader, "fixture"), "");
}

#[test]
fn truncated_rent_header_preserves_player_and_file() {
    run_isolated_rent_test("truncated_header");
}

#[test]
fn truncated_item_record_restores_only_complete_items() {
    run_isolated_rent_test("truncated_item");
}

#[test]
fn expected_missing_data_is_quiet_but_real_errors_are_logged() {
    run_isolated_rent_test("startup_logging");
}

fn run_isolated_rent_test(mode: &str) {
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    struct TempWorld(PathBuf);
    impl Drop for TempWorld {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let path = std::env::temp_dir().join(format!(
        "mud-r-rent-{}-{}",
        std::process::id(),
        NEXT_FILE.fetch_add(1, AtomicOrdering::Relaxed)
    ));
    fs::create_dir(&path).expect("create isolated rent directory");
    let temp = TempWorld(path);
    fs::create_dir_all(temp.0.join("plrobjs/A-E")).expect("create rent directory");
    fs::write(temp.0.join(".mud-r-rent-test"), b"isolated fixture").expect("create fixture marker");
    let mut child = Command::new(std::env::current_exe().expect("test executable"))
        .args([
            "--exact",
            "scenario_tests::isolated_inventory_worker",
            "--ignored",
            "--nocapture",
        ])
        .env("MUD_R_ISOLATED_RENT_DIR", &temp.0)
        .env("MUD_R_TEST_MODE", mode)
        .current_dir(&temp.0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start isolated rent test");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if child.try_wait().expect("poll isolated rent test").is_some() {
            break;
        }
        if Instant::now() >= deadline {
            child.kill().expect("stop timed-out rent test");
            child.wait().expect("reap timed-out rent test");
            panic!("isolated rent test exceeded 30 seconds");
        }
        thread::sleep(Duration::from_millis(10));
    }
    let output = child.wait_with_output().expect("collect rent test output");
    assert!(
        output.status.success(),
        "isolated rent test failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn register_rent_prototypes(world: &mut TestWorld) -> ObjId {
    use crate::db::LoadType;
    let mut key = ObjData {
        item_number: 0,
        in_room: NOWHERE,
        name: Rc::from("brass key"),
        short_description: Rc::from("a brass key"),
        description: Rc::from("A brass key lies here."),
        ..ObjData::default()
    };
    key.obj_flags.type_flag = ItemType::Key;
    key.obj_flags.wear_flags = WearFlags::TAKE;
    key.obj_flags.weight = 1;
    world.objs.get_mut(world.key).item_number = 0;
    world.db.obj_index.push(IndexData {
        vnum: 1000,
        number: 1,
        func: None,
    });
    world.db.obj_proto.push(key);

    let mut ring = ObjData {
        item_number: 1,
        in_room: NOWHERE,
        name: Rc::from("silver ring"),
        short_description: Rc::from("a silver ring"),
        description: Rc::from("A silver ring lies here."),
        ..ObjData::default()
    };
    ring.obj_flags.type_flag = ItemType::Other;
    ring.obj_flags.wear_flags = WearFlags::TAKE | WearFlags::FINGER;
    ring.obj_flags.weight = 1;
    world.db.obj_index.push(IndexData {
        vnum: 1001,
        number: 0,
        func: None,
    });
    world.db.obj_proto.push(ring);
    let ring = world
        .db
        .read_object(&mut world.objs, 1, LoadType::Real)
        .expect("instantiate ring prototype");
    world.db.obj_to_room(world.objs.get_mut(ring), 0);
    ring
}

#[inline(never)]
fn check_shop_sale_limits() {
    for limited_funds in [false, true] {
        let (mut world, keeper, stock) = shop_world_with_two_swords();
        world.db.shop_index[0].type_ = vec![
            crate::shops::ShopBuyData {
                type_: ItemType::Weapon as i32,
                keywords: Rc::from(""),
            },
            crate::shops::ShopBuyData {
                type_: NOTHING as i32,
                keywords: Rc::from(""),
            },
        ];
        world.command("buy 2 sword");
        assert_eq!(world.chars.get(world.player).is_carrying_n(), 2);
        if limited_funds {
            world.chars.get_mut(keeper).set_gold(35);
        }

        let output = world.command(if limited_funds {
            "sell 2 sword"
        } else {
            "sell sword"
        });

        if limited_funds {
            assert!(output.contains("I can only afford to buy 1"), "{output:?}");
        }
        assert_eq!(world.chars.get(world.player).get_gold(), 395);
        assert_eq!(
            world.chars.get(keeper).get_gold(),
            if limited_funds { 0 } else { 205 }
        );
        assert_eq!(world.chars.get(world.player).is_carrying_n(), 1);
        assert_eq!(world.chars.get(keeper).is_carrying_n(), 1);
        assert_eq!(
            stock
                .iter()
                .filter(|&&id| world.objs.get(id).carried_by == Some(world.player))
                .count(),
            1
        );
        assert_eq!(
            stock
                .iter()
                .filter(|&&id| world.objs.get(id).carried_by == Some(keeper))
                .count(),
            1
        );
    }
}

#[test]
#[ignore = "invoked only by the isolated parent scenario"]
fn isolated_inventory_worker() {
    use crate::objsave::{crash_crashsave, crash_load, crash_rentsave};
    let path = PathBuf::from(
        std::env::var_os("MUD_R_ISOLATED_RENT_DIR").expect("worker requires an isolated directory"),
    );
    assert_eq!(
        fs::canonicalize(".").unwrap(),
        fs::canonicalize(&path).unwrap()
    );
    assert!(path.starts_with(std::env::temp_dir()));
    assert_eq!(
        fs::read(path.join(".mud-r-rent-test")).unwrap(),
        b"isolated fixture"
    );

    if std::env::var("MUD_R_TEST_MODE").as_deref() == Ok("shop_sale_limits") {
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(check_shop_sale_limits)
            .expect("start shop sale worker")
            .join()
            .expect("shop sale worker failed");
        return;
    }

    if std::env::var("MUD_R_TEST_MODE").as_deref() == Ok("idle_void") {
        let mut world = TestWorld::new();
        let (_player_file, file) = TempPlayerFile::new();
        world.db.player_fl = Some(file);
        world.chars.get_mut(world.player).set_pfilepos(0);
        world.chars.get_mut(world.player).set_was_in(NOWHERE);
        world.chars.get_mut(world.player).char_specials.timer = crate::config::IDLE_VOID - 1;
        let guard = *world.db.world[0]
            .peoples
            .iter()
            .find(|&&id| world.chars.get(id).is_npc())
            .unwrap();
        world.chars.get_mut(guard).set_max_hit(100);
        world.chars.get_mut(guard).set_hit(100);
        world.db.character_list.push(world.player);
        world.game.set_fighting(
            &mut world.chars,
            &mut world.db,
            &mut world.objs,
            world.player,
            guard,
        );
        world.game.set_fighting(
            &mut world.chars,
            &mut world.db,
            &mut world.objs,
            guard,
            world.player,
        );

        world.game.point_update(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
        );
        assert_eq!(
            world.chars.get(world.player).char_specials.timer,
            crate::config::IDLE_VOID
        );
        assert_eq!(world.chars.get(world.player).in_room(), 0);
        assert_eq!(world.chars.get(world.player).fighting_id(), Some(guard));
        assert_eq!(world.chars.get(guard).fighting_id(), Some(world.player));
        assert_eq!(
            world
                .db
                .player_fl
                .as_ref()
                .unwrap()
                .metadata()
                .unwrap()
                .len(),
            0
        );

        world.game.point_update(
            &mut world.chars,
            &mut world.db,
            &mut world.texts,
            &mut world.objs,
        );
        assert_eq!(world.chars.get(world.player).in_room(), 1);
        assert_eq!(world.chars.get(world.player).get_was_in(), 0);
        assert!(!world.db.world[0].peoples.contains(&world.player));
        assert!(world.db.world[1].peoples.contains(&world.player));
        assert_eq!(world.chars.get(world.player).fighting_id(), None);
        assert_eq!(world.chars.get(guard).fighting_id(), None);
        assert_eq!(world.chars.get(world.player).get_pos(), Position::Standing);
        assert_eq!(world.chars.get(guard).get_pos(), Position::Standing);
        assert!(world.db.combat_list.is_empty());
        assert!(
            world
                .db
                .player_fl
                .as_ref()
                .unwrap()
                .metadata()
                .unwrap()
                .len()
                > 0
        );
        let mut crash_path = String::new();
        assert!(crate::util::get_filename(
            &mut crash_path,
            crate::util::FileType::Crash,
            "Alice"
        ));
        assert!(fs::metadata(crash_path).unwrap().len() > 0);
        let output = String::from_utf8_lossy(&world.game.descriptors.get(world.descriptor).output);
        assert!(output.contains("pulled into a void"), "{output:?}");
        return;
    }

    if std::env::var("MUD_R_TEST_MODE").as_deref() == Ok("cleanup_effects") {
        let mut world = TestWorld::new();
        let mut prototype = CharData::default();
        prototype.affected.push(AffectedType {
            _type: 1,
            duration: 1,
            modifier: 0,
            location: ApplyType::None,
            bitvector: AffectFlags::empty(),
        });
        world.db.mob_protos.push(prototype);
        world.db.destroy_db(
            &mut world.game.descriptors,
            &mut world.chars,
            &mut world.objs,
        );
        assert!(world.db.mob_protos.is_empty());
        assert!(world.db.world.is_empty());
        return;
    }

    if std::env::var("MUD_R_TEST_MODE").as_deref() == Ok("startup_logging") {
        struct TestLogger(std::sync::Mutex<Vec<String>>);
        impl log::Log for TestLogger {
            fn enabled(&self, _: &log::Metadata<'_>) -> bool {
                true
            }
            fn log(&self, record: &log::Record<'_>) {
                self.0.lock().unwrap().push(record.args().to_string());
            }
            fn flush(&self) {}
        }
        static LOGGER: TestLogger = TestLogger(std::sync::Mutex::new(Vec::new()));
        log::set_logger(&LOGGER).unwrap();
        log::set_max_level(log::LevelFilter::Error);
        let mut world = TestWorld::new();
        let mut descriptor = DescriptorData::default();
        assert_eq!(descriptor.make_prompt(&world.chars), "");
        assert!(LOGGER.0.lock().unwrap().is_empty());
        descriptor.set_state(ConState::ConPlaying);
        assert_eq!(descriptor.make_prompt(&world.chars), "");
        assert!(LOGGER
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|message| message.contains("make_prompt: no character")));
        LOGGER.0.lock().unwrap().clear();
        crate::boards::board_load_board(&mut world.db.boards, &mut world.texts, 0);
        assert!(LOGGER.0.lock().unwrap().is_empty());
        fs::write(path.join("etc"), b"not a directory").unwrap();
        crate::boards::board_load_board(&mut world.db.boards, &mut world.texts, 0);
        assert!(
            !LOGGER.0.lock().unwrap().is_empty(),
            "a board read error should be logged"
        );
        return;
    }

    if std::env::var("MUD_R_TEST_MODE").as_deref() == Ok("held_weapon_class") {
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                for (class, equipped) in [(Class::Warrior, true), (Class::MagicUser, false)] {
                    let mut original = TestWorld::new();
                    let weapon = register_rent_prototypes(&mut original);
                    original.objs.get_mut(weapon).set_obj_type(ItemType::Weapon);
                    original
                        .objs
                        .get_mut(weapon)
                        .set_obj_wear(WearFlags::TAKE | WearFlags::WIELD);
                    original.db.obj_from_room(original.objs.get_mut(weapon));
                    original.objs.get_mut(weapon).set_in_room(NOWHERE);
                    crate::handler::equip_char(
                        &mut original.game.descriptors,
                        &mut original.chars,
                        &mut original.db,
                        &mut original.objs,
                        original.player,
                        weapon,
                        WEAR_HOLD,
                    );
                    assert_eq!(
                        original.chars.get(original.player).get_eq(WEAR_HOLD),
                        Some(weapon)
                    );
                    crash_crashsave(
                        &mut original.chars,
                        &mut original.db,
                        &mut original.objs,
                        original.player,
                    );
                    drop(original);

                    let mut restored = TestWorld::new();
                    register_rent_prototypes(&mut restored);
                    restored.db.obj_proto[1].set_obj_type(ItemType::Weapon);
                    restored.db.obj_proto[1].set_obj_wear(WearFlags::TAKE | WearFlags::WIELD);
                    restored.chars.get_mut(restored.player).set_class(class);
                    assert_eq!(
                        crash_load(
                            &mut restored.game,
                            &mut restored.chars,
                            &mut restored.db,
                            &mut restored.texts,
                            &mut restored.objs,
                            restored.player
                        ),
                        1
                    );
                    let player = restored.chars.get(restored.player);
                    if equipped {
                        let item = player
                            .get_eq(WEAR_HOLD)
                            .expect("warrior holds restored weapon");
                        assert_eq!(restored.objs.get(item).worn_by, Some(restored.player));
                        assert!(player.carrying.is_empty());
                    } else {
                        assert!(player.get_eq(WEAR_HOLD).is_none());
                        assert_eq!(player.carrying.len(), 1);
                        assert_eq!(
                            restored.objs.get(player.carrying[0]).carried_by,
                            Some(restored.player)
                        );
                    }
                }
            })
            .expect("start held weapon worker")
            .join()
            .expect("held weapon worker failed");
        return;
    }

    if std::env::var("MUD_R_TEST_MODE").as_deref() == Ok("missing") {
        let rent_file = path.join("plrobjs/A-E/alice.objs");
        assert!(!rent_file.exists());
        let mut world = TestWorld::new();
        register_rent_prototypes(&mut world);
        world.chars.get_mut(world.player).set_gold(10);
        world.chars.get_mut(world.player).set_bank_gold(29);
        assert_eq!(
            crash_load(
                &mut world.game,
                &mut world.chars,
                &mut world.db,
                &mut world.texts,
                &mut world.objs,
                world.player
            ),
            1
        );
        let player = world.chars.get(world.player);
        assert_eq!((player.get_gold(), player.get_bank_gold()), (10, 29));
        assert!(player.carrying.is_empty());
        assert!((0..NUM_WEARS).all(|slot| player.get_eq(slot).is_none()));
        assert_eq!(player.is_carrying_n(), 0);
        assert_eq!(player.is_carrying_w(), 0);
        assert!(!rent_file.exists());
        return;
    }

    if std::env::var("MUD_R_TEST_MODE").as_deref() == Ok("truncated_header") {
        let rent_file = path.join("plrobjs/A-E/alice.objs");
        for contents in [&[][..], &[42_u8, 17, 8][..]] {
            fs::write(&rent_file, contents).expect("write truncated rent header");
            let mut world = TestWorld::new();
            let ring = register_rent_prototypes(&mut world);
            world.command("get key");
            world.command("get ring");
            world.command("wear ring");
            let slot = (0..NUM_WEARS)
                .find(|&slot| world.chars.get(world.player).get_eq(slot) == Some(ring))
                .unwrap();
            world.chars.get_mut(world.player).set_gold(10);
            world.chars.get_mut(world.player).set_bank_gold(29);
            assert_eq!(
                crash_load(
                    &mut world.game,
                    &mut world.chars,
                    &mut world.db,
                    &mut world.texts,
                    &mut world.objs,
                    world.player
                ),
                1
            );
            let player = world.chars.get(world.player);
            assert_eq!((player.get_gold(), player.get_bank_gold()), (10, 29));
            assert_eq!(player.carrying, vec![world.key]);
            assert_eq!(player.get_eq(slot), Some(ring));
            assert_eq!(player.is_carrying_n(), 1);
            assert_eq!(player.is_carrying_w(), 1);
            assert_eq!(fs::read(&rent_file).unwrap(), contents);
        }
        return;
    }

    if std::env::var("MUD_R_TEST_MODE").as_deref() == Ok("identical_inventory") {
        let mut before = TestWorld::new();
        let first = register_rent_prototypes(&mut before);
        assert!(before.command("get ring").contains("You get a silver ring"));
        let second = before
            .db
            .read_object(&mut before.objs, 1, crate::db::LoadType::Real)
            .unwrap();
        crate::handler::obj_to_char(
            before.objs.get_mut(second),
            before.chars.get_mut(before.player),
        );
        before.objs.get_mut(first).set_obj_val(0, 11);
        before.objs.get_mut(first).set_obj_timer(21);
        before.objs.get_mut(second).set_obj_val(0, 12);
        before.objs.get_mut(second).set_obj_timer(22);
        assert_ne!(first, second);
        crash_crashsave(
            &mut before.chars,
            &mut before.db,
            &mut before.objs,
            before.player,
        );
        drop(before);
        let mut after = TestWorld::new();
        register_rent_prototypes(&mut after);
        assert_eq!(
            crash_load(
                &mut after.game,
                &mut after.chars,
                &mut after.db,
                &mut after.texts,
                &mut after.objs,
                after.player
            ),
            1
        );
        let player = after.chars.get(after.player);
        assert_eq!(player.carrying.len(), 2);
        assert_ne!(player.carrying[0], player.carrying[1]);
        let mut properties: Vec<_> = player
            .carrying
            .iter()
            .map(|&id| {
                let object = after.objs.get(id);
                assert_eq!(object.name.as_ref(), "silver ring");
                assert_eq!(object.carried_by, Some(after.player));
                (object.get_obj_val(0), object.get_obj_timer())
            })
            .collect();
        properties.sort_unstable();
        assert_eq!(properties, vec![(11, 21), (12, 22)]);
        assert_eq!((player.is_carrying_n(), player.is_carrying_w()), (2, 2));
        return;
    }

    let mut original = TestWorld::new();
    let ring = register_rent_prototypes(&mut original);
    assert!(original.command("get key").contains("You get a brass key"));
    original.objs.get_mut(original.key).set_obj_val(0, 42);
    original.objs.get_mut(original.key).set_obj_timer(17);
    assert!(original
        .command("get ring")
        .contains("You get a silver ring"));
    original.command("wear ring");
    let worn_slot = (0..NUM_WEARS)
        .find(|&slot| original.chars.get(original.player).get_eq(slot) == Some(ring))
        .expect("ring was equipped");
    if std::env::var("MUD_R_TEST_MODE").as_deref() == Ok("class_restricted_equipment") {
        original
            .objs
            .get_mut(ring)
            .set_obj_extra_bit(ExtraFlags::ANTI_MAGIC_USER);
    }
    crash_crashsave(
        &mut original.chars,
        &mut original.db,
        &mut original.objs,
        original.player,
    );
    assert!(path.join("plrobjs/A-E/alice.objs").is_file());
    drop(original);

    if std::env::var("MUD_R_TEST_MODE").as_deref() == Ok("removed_equipment") {
        let mut world = TestWorld::new();
        register_rent_prototypes(&mut world);
        // Keep the index sorted while making the saved ring vnum unavailable.
        world.db.obj_index[1].vnum = 1002;
        assert_eq!(
            crash_load(
                &mut world.game,
                &mut world.chars,
                &mut world.db,
                &mut world.texts,
                &mut world.objs,
                world.player
            ),
            1
        );
        let player = world.chars.get(world.player);
        assert!(player.get_eq(worn_slot).is_none());
        assert_eq!(player.carrying.len(), 1);
        let key = world.objs.get(player.carrying[0]);
        assert_eq!(key.name.as_ref(), "brass key");
        assert_eq!(key.carried_by, Some(world.player));
        assert_eq!((key.get_obj_val(0), key.get_obj_timer()), (42, 17));
        assert_eq!((player.is_carrying_n(), player.is_carrying_w()), (1, 1));
        return;
    }

    if std::env::var("MUD_R_TEST_MODE").as_deref() == Ok("occupied_slot") {
        let mut world = TestWorld::new();
        let existing_ring = register_rent_prototypes(&mut world);
        world.command("get ring");
        world.command("wear ring");
        assert_eq!(
            world.chars.get(world.player).get_eq(worn_slot),
            Some(existing_ring)
        );
        assert_eq!(
            crash_load(
                &mut world.game,
                &mut world.chars,
                &mut world.db,
                &mut world.texts,
                &mut world.objs,
                world.player
            ),
            1
        );
        let player = world.chars.get(world.player);
        assert_eq!(player.get_eq(worn_slot), Some(existing_ring));
        assert_eq!(player.carrying.len(), 2);
        let restored_ring = *player
            .carrying
            .iter()
            .find(|&&id| world.objs.get(id).name.as_ref() == "silver ring")
            .expect("restored ring in inventory");
        assert_ne!(restored_ring, existing_ring);
        assert_eq!(world.objs.get(restored_ring).carried_by, Some(world.player));
        assert!(player
            .carrying
            .iter()
            .any(|&id| world.objs.get(id).name.as_ref() == "brass key"));
        assert_eq!((player.is_carrying_n(), player.is_carrying_w()), (2, 2));
        return;
    }

    if std::env::var("MUD_R_TEST_MODE").as_deref() == Ok("class_restricted_equipment") {
        let mut world = TestWorld::new();
        register_rent_prototypes(&mut world);
        world
            .chars
            .get_mut(world.player)
            .set_class(Class::MagicUser);
        assert_eq!(
            crash_load(
                &mut world.game,
                &mut world.chars,
                &mut world.db,
                &mut world.texts,
                &mut world.objs,
                world.player
            ),
            1
        );
        let player = world.chars.get(world.player);
        assert!(player.get_eq(worn_slot).is_none());
        assert_eq!(player.carrying.len(), 2);
        let ring = *player
            .carrying
            .iter()
            .find(|&&id| world.objs.get(id).name.as_ref() == "silver ring")
            .expect("restricted ring restored to inventory");
        assert!(world
            .objs
            .get(ring)
            .obj_flagged(ExtraFlags::ANTI_MAGIC_USER));
        assert_eq!(world.objs.get(ring).carried_by, Some(world.player));
        assert_eq!(world.objs.get(ring).worn_by, None);
        assert_eq!((player.is_carrying_n(), player.is_carrying_w()), (2, 2));
        return;
    }

    if std::env::var("MUD_R_TEST_MODE").as_deref() == Ok("changed_wear_flags") {
        let mut world = TestWorld::new();
        register_rent_prototypes(&mut world);
        world.db.obj_proto[1].obj_flags.wear_flags = WearFlags::TAKE;
        assert_eq!(
            crash_load(
                &mut world.game,
                &mut world.chars,
                &mut world.db,
                &mut world.texts,
                &mut world.objs,
                world.player
            ),
            1
        );
        let player = world.chars.get(world.player);
        assert!(player.get_eq(worn_slot).is_none());
        assert_eq!(player.carrying.len(), 2);
        let ring = *player
            .carrying
            .iter()
            .find(|&&id| world.objs.get(id).name.as_ref() == "silver ring")
            .expect("ring restored to inventory");
        assert_eq!(world.objs.get(ring).carried_by, Some(world.player));
        assert!(!world.objs.get(ring).can_wear(WearFlags::FINGER));
        assert!(player
            .carrying
            .iter()
            .any(|&id| world.objs.get(id).name.as_ref() == "brass key"));
        assert_eq!((player.is_carrying_n(), player.is_carrying_w()), (2, 2));
        return;
    }

    let mut restored = TestWorld::new();
    register_rent_prototypes(&mut restored);
    assert_eq!(
        crash_load(
            &mut restored.game,
            &mut restored.chars,
            &mut restored.db,
            &mut restored.texts,
            &mut restored.objs,
            restored.player
        ),
        1
    );
    let player = restored.chars.get(restored.player);
    assert_eq!(player.carrying.len(), 1);
    let key = restored.objs.get(player.carrying[0]);
    assert_eq!(key.name.as_ref(), "brass key");
    assert_eq!(key.carried_by, Some(restored.player));
    assert_eq!(key.get_obj_val(0), 42);
    assert_eq!(key.get_obj_timer(), 17);
    assert_eq!(key.get_obj_weight(), 1);
    let worn = player
        .get_eq(worn_slot)
        .expect("ring restored to original slot");
    assert_eq!(restored.objs.get(worn).name.as_ref(), "silver ring");

    if std::env::var("MUD_R_TEST_MODE").as_deref() == Ok("truncated_item") {
        struct TestLogger(std::sync::Mutex<Vec<String>>);
        impl log::Log for TestLogger {
            fn enabled(&self, _: &log::Metadata<'_>) -> bool {
                true
            }
            fn log(&self, record: &log::Record<'_>) {
                self.0.lock().unwrap().push(record.args().to_string());
            }
            fn flush(&self) {}
        }
        static LOGGER: TestLogger = TestLogger(std::sync::Mutex::new(Vec::new()));
        log::set_logger(&LOGGER).unwrap();
        log::set_max_level(log::LevelFilter::Error);
        let rent_file = path.join("plrobjs/A-E/alice.objs");
        let header_size = std::mem::size_of::<RentInfo>();
        let item_size = std::mem::size_of::<ObjFileElem>();
        let file = OpenOptions::new().write(true).open(&rent_file).unwrap();
        assert_eq!(
            file.metadata().unwrap().len(),
            (header_size + 2 * item_size) as u64
        );
        file.set_len((header_size + item_size + item_size / 2) as u64)
            .unwrap();
        drop(file);
        let partial = fs::read(&rent_file).unwrap()[header_size + item_size..].to_vec();
        let mut after = TestWorld::new();
        register_rent_prototypes(&mut after);
        after.chars.get_mut(after.player).set_gold(10);
        after.chars.get_mut(after.player).set_bank_gold(29);
        assert_eq!(
            crash_load(
                &mut after.game,
                &mut after.chars,
                &mut after.db,
                &mut after.texts,
                &mut after.objs,
                after.player
            ),
            1
        );
        assert!(LOGGER
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|message| message.contains("Truncated item record")
                && message.contains("alice.objs")));
        let player = after.chars.get(after.player);
        assert_eq!((player.get_gold(), player.get_bank_gold()), (10, 29));
        assert!(player.carrying.is_empty());
        let ring = player
            .get_eq(worn_slot)
            .expect("complete ring record restored");
        assert_eq!(after.objs.get(ring).name.as_ref(), "silver ring");
        assert_eq!((player.is_carrying_n(), player.is_carrying_w()), (0, 0));
        assert_eq!(
            &fs::read(&rent_file).unwrap()[header_size + item_size..],
            partial
        );
        OpenOptions::new()
            .write(true)
            .open(&rent_file)
            .unwrap()
            .set_len((header_size + item_size) as u64)
            .unwrap();
        LOGGER.0.lock().unwrap().clear();
        let mut clean = TestWorld::new();
        register_rent_prototypes(&mut clean);
        assert_eq!(
            crash_load(
                &mut clean.game,
                &mut clean.chars,
                &mut clean.db,
                &mut clean.texts,
                &mut clean.objs,
                clean.player
            ),
            1
        );
        assert!(clean.chars.get(clean.player).get_eq(worn_slot).is_some());
        assert!(!LOGGER
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|message| message.contains("Truncated item record")));
        return;
    }

    let mode = std::env::var("MUD_R_TEST_MODE");
    if matches!(
        mode.as_deref(),
        Ok("rent" | "exact_rent" | "short_rent" | "one_day_rent" | "cash_only_rent")
    ) {
        use std::os::unix::fs::FileExt;
        let bank = if mode.as_deref() == Ok("exact_rent") {
            30
        } else {
            100
        };
        let short_rent = mode.as_deref() == Ok("short_rent");
        let cash_only = mode.as_deref() == Ok("cash_only_rent");
        let initial_gold = if cash_only { 50 } else { 10 };
        let remaining_gold = if short_rent {
            10
        } else if cash_only {
            30
        } else {
            0
        };
        let remaining_bank = if short_rent || cash_only {
            bank
        } else if mode.as_deref() == Ok("one_day_rent") {
            bank - 10
        } else {
            bank - 30
        };
        let mut before = TestWorld::new();
        let ring = register_rent_prototypes(&mut before);
        before.command("get key");
        before.command("get ring");
        before.command("wear ring");
        let spare = before
            .db
            .read_object(&mut before.objs, 1, crate::db::LoadType::Real)
            .unwrap();
        crate::handler::obj_to_char(
            before.objs.get_mut(spare),
            before.chars.get_mut(before.player),
        );
        let slot = (0..NUM_WEARS)
            .find(|&slot| before.chars.get(before.player).get_eq(slot) == Some(ring))
            .expect("ring was equipped before renting");
        before.chars.get_mut(before.player).set_gold(initial_gold);
        before.chars.get_mut(before.player).set_bank_gold(bank);
        crash_rentsave(
            &mut before.chars,
            &mut before.db,
            &mut before.objs,
            before.player,
            20,
        );
        // The child's 30-second timeout keeps the short case safely below a day.
        let elapsed = if short_rent {
            crate::util::SECS_PER_REAL_DAY as i64 - 60
        } else if matches!(mode.as_deref(), Ok("one_day_rent" | "cash_only_rent")) {
            crate::util::SECS_PER_REAL_DAY as i64 + 10
        } else {
            2 * crate::util::SECS_PER_REAL_DAY as i64 + 10
        };
        let saved_at = crate::util::time_now() as i64 - elapsed;
        OpenOptions::new()
            .write(true)
            .open(path.join("plrobjs/A-E/alice.objs"))
            .unwrap()
            .write_all_at(
                &saved_at.to_ne_bytes(),
                std::mem::offset_of!(RentInfo, time) as u64,
            )
            .unwrap();
        let mut after = TestWorld::new();
        register_rent_prototypes(&mut after);
        after.chars.get_mut(after.player).set_gold(initial_gold);
        after.chars.get_mut(after.player).set_bank_gold(bank);
        let (player_file, file) = TempPlayerFile::new();
        after.db.player_fl = Some(file);
        after.chars.get_mut(after.player).pfilepos = 0;
        assert_eq!(
            crash_load(
                &mut after.game,
                &mut after.chars,
                &mut after.db,
                &mut after.texts,
                &mut after.objs,
                after.player
            ),
            0
        );
        let player = after.chars.get(after.player);
        assert_eq!(
            (player.get_gold(), player.get_bank_gold()),
            (remaining_gold, remaining_bank)
        );
        assert_eq!(player.carrying.len(), 1);
        assert_eq!(
            after.objs.get(player.carrying[0]).name.as_ref(),
            "silver ring"
        );
        assert_eq!(
            after
                .objs
                .get(player.get_eq(slot).expect("restored ring"))
                .name
                .as_ref(),
            "silver ring"
        );

        // Reload the player record through a fresh database before reconnecting.
        let mut player_db = DB::new(&mut after.texts);
        player_db.player_fl = Some(
            OpenOptions::new()
                .read(true)
                .write(true)
                .open(&player_file.0)
                .unwrap(),
        );
        assert_eq!(player_db.create_entry("Alice"), 0);
        let mut record = CharFileU::default();
        assert_eq!(player_db.load_char("alice", &mut record), Some(0));
        let mut saved_player = CharData::default();
        store_to_char(&mut after.texts, &record, &mut saved_player);
        assert_eq!(
            (saved_player.get_gold(), saved_player.get_bank_gold()),
            (remaining_gold, remaining_bank)
        );

        let mut again = TestWorld::new();
        register_rent_prototypes(&mut again);
        again
            .chars
            .get_mut(again.player)
            .set_gold(saved_player.get_gold());
        again
            .chars
            .get_mut(again.player)
            .set_bank_gold(saved_player.get_bank_gold());
        assert_eq!(
            crash_load(
                &mut again.game,
                &mut again.chars,
                &mut again.db,
                &mut again.texts,
                &mut again.objs,
                again.player
            ),
            1
        );
        let player = again.chars.get(again.player);
        assert_eq!(
            (player.get_gold(), player.get_bank_gold()),
            (remaining_gold, remaining_bank)
        );
        assert_eq!(player.carrying.len(), 1);
        assert_eq!(
            again
                .objs
                .get(player.get_eq(slot).expect("ring restored again"))
                .name
                .as_ref(),
            "silver ring"
        );
    }

    if std::env::var("MUD_R_TEST_MODE").as_deref() == Ok("unpaid") {
        use std::os::unix::fs::FileExt;
        let mut before = TestWorld::new();
        let ring = register_rent_prototypes(&mut before);
        before.command("get ring");
        before.command("wear ring");
        let slot = (0..NUM_WEARS)
            .find(|&slot| before.chars.get(before.player).get_eq(slot) == Some(ring))
            .expect("ring was equipped before renting");
        let spare = before
            .db
            .read_object(&mut before.objs, 1, crate::db::LoadType::Real)
            .unwrap();
        crate::handler::obj_to_char(
            before.objs.get_mut(spare),
            before.chars.get_mut(before.player),
        );
        crash_rentsave(
            &mut before.chars,
            &mut before.db,
            &mut before.objs,
            before.player,
            20,
        );
        let saved_at =
            crate::util::time_now() as i64 - 2 * crate::util::SECS_PER_REAL_DAY as i64 - 10;
        OpenOptions::new()
            .write(true)
            .open(path.join("plrobjs/A-E/alice.objs"))
            .unwrap()
            .write_all_at(
                &saved_at.to_ne_bytes(),
                std::mem::offset_of!(RentInfo, time) as u64,
            )
            .unwrap();

        let mut after = TestWorld::new();
        register_rent_prototypes(&mut after);
        after.chars.get_mut(after.player).set_gold(10);
        after.chars.get_mut(after.player).set_bank_gold(29);
        assert_eq!(
            crash_load(
                &mut after.game,
                &mut after.chars,
                &mut after.db,
                &mut after.texts,
                &mut after.objs,
                after.player
            ),
            2
        );
        let player = after.chars.get(after.player);
        assert_eq!((player.get_gold(), player.get_bank_gold()), (10, 29));
        assert!(player.carrying.is_empty());
        assert!(player.get_eq(slot).is_none());

        // The discarded equipment must not return on a subsequent load.
        let mut again = TestWorld::new();
        register_rent_prototypes(&mut again);
        again.chars.get_mut(again.player).set_gold(10);
        again.chars.get_mut(again.player).set_bank_gold(29);
        assert_eq!(
            crash_load(
                &mut again.game,
                &mut again.chars,
                &mut again.db,
                &mut again.texts,
                &mut again.objs,
                again.player
            ),
            1
        );
        let player = again.chars.get(again.player);
        assert_eq!((player.get_gold(), player.get_bank_gold()), (10, 29));
        assert!(player.carrying.is_empty());
        assert!(player.get_eq(slot).is_none());
    }

    let rent_mode = std::env::var("MUD_R_TEST_MODE");
    if matches!(
        rent_mode.as_deref(),
        Ok("rented_container" | "rented_nested" | "rented_nested_key")
    ) {
        use std::os::unix::fs::FileExt;
        let nested = matches!(
            rent_mode.as_deref(),
            Ok("rented_nested" | "rented_nested_key")
        );
        let with_key = rent_mode.as_deref() == Ok("rented_nested_key");
        fn register_bag(world: &mut TestWorld) {
            let mut bag = ObjData {
                item_number: 2,
                in_room: NOWHERE,
                name: Rc::from("canvas bag"),
                short_description: Rc::from("a canvas bag"),
                ..ObjData::default()
            };
            bag.obj_flags.type_flag = ItemType::Container;
            bag.obj_flags.wear_flags = WearFlags::TAKE;
            bag.obj_flags.weight = 1;
            bag.set_obj_val(0, 20);
            world.db.obj_index.push(IndexData {
                vnum: 1002,
                number: 0,
                func: None,
            });
            world.db.obj_proto.push(bag);
        }
        fn register_pouch(world: &mut TestWorld) {
            let mut pouch = ObjData {
                item_number: 3,
                in_room: NOWHERE,
                name: Rc::from("leather pouch"),
                short_description: Rc::from("a leather pouch"),
                ..ObjData::default()
            };
            pouch.obj_flags.type_flag = ItemType::Container;
            pouch.obj_flags.wear_flags = WearFlags::TAKE;
            pouch.obj_flags.weight = 1;
            pouch.set_obj_val(0, 10);
            world.db.obj_index.push(IndexData {
                vnum: 1003,
                number: 0,
                func: None,
            });
            world.db.obj_proto.push(pouch);
        }
        let mut before = TestWorld::new();
        let ring = register_rent_prototypes(&mut before);
        register_bag(&mut before);
        if nested {
            register_pouch(&mut before);
        }
        let bag = before
            .db
            .read_object(&mut before.objs, 2, crate::db::LoadType::Real)
            .unwrap();
        before.db.obj_to_room(before.objs.get_mut(bag), 0);
        before.command("get bag");
        before.command("get ring");
        if nested {
            let pouch = before
                .db
                .read_object(&mut before.objs, 3, crate::db::LoadType::Real)
                .unwrap();
            before.db.obj_to_room(before.objs.get_mut(pouch), 0);
            before.command("get pouch");
            before.command("put ring pouch");
            if with_key {
                before.command("get key");
                before.command("put key pouch");
                assert!(before.objs.get(pouch).contains.contains(&before.key));
            }
            before.command("put pouch bag");
            assert_eq!(before.objs.get(bag).contains, vec![pouch]);
            assert!(before.objs.get(pouch).contains.contains(&ring));
            assert_eq!(
                before.objs.get(pouch).contains.len(),
                if with_key { 2 } else { 1 }
            );
        } else {
            before.command("put ring bag");
            assert_eq!(before.objs.get(bag).contains, vec![ring]);
        }
        before.chars.get_mut(before.player).set_gold(30);
        crash_rentsave(
            &mut before.chars,
            &mut before.db,
            &mut before.objs,
            before.player,
            10,
        );
        let saved_at =
            crate::util::time_now() as i64 - 2 * crate::util::SECS_PER_REAL_DAY as i64 - 10;
        OpenOptions::new()
            .write(true)
            .open(path.join("plrobjs/A-E/alice.objs"))
            .unwrap()
            .write_all_at(
                &saved_at.to_ne_bytes(),
                std::mem::offset_of!(RentInfo, time) as u64,
            )
            .unwrap();
        let mut after = TestWorld::new();
        register_rent_prototypes(&mut after);
        register_bag(&mut after);
        if nested {
            register_pouch(&mut after);
        }
        after.chars.get_mut(after.player).set_gold(30);
        let (_player_file, file) = TempPlayerFile::new();
        after.db.player_fl = Some(file);
        assert_eq!(
            crash_load(
                &mut after.game,
                &mut after.chars,
                &mut after.db,
                &mut after.texts,
                &mut after.objs,
                after.player
            ),
            0
        );
        let player = after.chars.get(after.player);
        assert_eq!(player.get_gold(), 10);
        assert_eq!(player.carrying.len(), 1);
        let bag_id = player.carrying[0];
        let bag = after.objs.get(bag_id);
        assert_eq!(bag.name.as_ref(), "canvas bag");
        assert_eq!(bag.contains.len(), 1);
        let (ring_id, parent, weight) = if nested {
            let pouch_id = bag.contains[0];
            let pouch = after.objs.get(pouch_id);
            assert_eq!(pouch.name.as_ref(), "leather pouch");
            assert_eq!(pouch.in_obj, Some(bag_id));
            assert_eq!(pouch.contains.len(), 1);
            assert_eq!(pouch.get_obj_weight(), 2);
            (pouch.contains[0], pouch_id, 3)
        } else {
            (bag.contains[0], bag_id, 2)
        };
        let ring = after.objs.get(ring_id);
        assert_eq!(ring.name.as_ref(), "silver ring");
        assert_eq!(ring.in_obj, Some(parent));
        assert_eq!(bag.get_obj_weight(), weight);
        assert_eq!(player.is_carrying_n(), 1);
        assert_eq!(player.is_carrying_w(), weight);
    }

    if std::env::var("MUD_R_TEST_MODE").as_deref() == Ok("nested") {
        // Container persistence is a separate case: preserve both the object and
        // its membership after a crash save and reload.
        let mut before = TestWorld::new();
        register_rent_prototypes(&mut before);
        let mut bag = ObjData {
            item_number: 2,
            in_room: NOWHERE,
            name: Rc::from("canvas bag"),
            short_description: Rc::from("a canvas bag"),
            ..ObjData::default()
        };
        bag.obj_flags.type_flag = ItemType::Container;
        bag.obj_flags.wear_flags = WearFlags::TAKE | WearFlags::HOLD;
        bag.obj_flags.weight = 1;
        bag.set_obj_val(0, 20);
        before.db.obj_index.push(IndexData {
            vnum: 1002,
            number: 0,
            func: None,
        });
        before.db.obj_proto.push(bag);
        let bag_id = before
            .db
            .read_object(&mut before.objs, 2, crate::db::LoadType::Real)
            .unwrap();
        before.db.obj_to_room(before.objs.get_mut(bag_id), 0);
        before.command("get key");
        before.command("get bag");
        before.command("put key bag");
        assert!(before.objs.get(bag_id).contains.contains(&before.key));
        crash_crashsave(
            &mut before.chars,
            &mut before.db,
            &mut before.objs,
            before.player,
        );
        // A fresh object depot ensures the item cannot survive only in memory.
        let mut after = TestWorld::new();
        register_rent_prototypes(&mut after);
        after.db.obj_index.push(IndexData {
            vnum: 1002,
            number: 0,
            func: None,
        });
        after.db.obj_proto.push(before.db.obj_proto.pop().unwrap());
        assert_eq!(
            crash_load(
                &mut after.game,
                &mut after.chars,
                &mut after.db,
                &mut after.texts,
                &mut after.objs,
                after.player
            ),
            1
        );
        let player = after.chars.get(after.player);
        let bag_id = *player
            .carrying
            .iter()
            .find(|&&id| after.objs.get(id).name.as_ref() == "canvas bag")
            .expect("restored bag");
        let bag = after.objs.get(bag_id);
        assert_eq!(
            bag.contains.len(),
            1,
            "the key should remain inside the bag"
        );
        assert_eq!(after.objs.get(bag.contains[0]).name.as_ref(), "brass key");
        assert_eq!(bag.get_obj_weight(), 2);
        assert_eq!(player.is_carrying_n(), 1);
        assert_eq!(
            player.is_carrying_w(),
            2,
            "carrying: {:?}",
            player
                .carrying
                .iter()
                .map(|&id| (
                    after.objs.get(id).name.to_string(),
                    after.objs.get(id).get_obj_weight()
                ))
                .collect::<Vec<_>>()
        );
        assert_eq!(after.objs.get(bag.contains[0]).in_obj, Some(bag_id));

        // If a container prototype is removed, its contents must stay accessible.
        let mut orphaned = TestWorld::new();
        register_rent_prototypes(&mut orphaned);
        assert_eq!(
            crash_load(
                &mut orphaned.game,
                &mut orphaned.chars,
                &mut orphaned.db,
                &mut orphaned.texts,
                &mut orphaned.objs,
                orphaned.player
            ),
            1
        );
        let carrying = &orphaned.chars.get(orphaned.player).carrying;
        assert_eq!(carrying.len(), 1);
        assert_eq!(orphaned.objs.get(carrying[0]).name.as_ref(), "brass key");

        before.command("grab bag");
        assert_eq!(
            before.chars.get(before.player).get_eq(WEAR_HOLD),
            Some(bag_id)
        );
        crash_crashsave(
            &mut before.chars,
            &mut before.db,
            &mut before.objs,
            before.player,
        );
        let mut equipped = TestWorld::new();
        register_rent_prototypes(&mut equipped);
        equipped.db.obj_index.push(IndexData {
            vnum: 1002,
            number: 0,
            func: None,
        });
        // Recreate the bag prototype for the fresh database.
        let mut proto = ObjData {
            item_number: 2,
            in_room: NOWHERE,
            name: Rc::from("canvas bag"),
            short_description: Rc::from("a canvas bag"),
            ..ObjData::default()
        };
        proto.obj_flags.type_flag = ItemType::Container;
        proto.obj_flags.wear_flags = WearFlags::TAKE | WearFlags::HOLD;
        proto.obj_flags.weight = 1;
        equipped.db.obj_proto.push(proto);
        assert_eq!(
            crash_load(
                &mut equipped.game,
                &mut equipped.chars,
                &mut equipped.db,
                &mut equipped.texts,
                &mut equipped.objs,
                equipped.player
            ),
            1
        );
        let held = equipped
            .chars
            .get(equipped.player)
            .get_eq(WEAR_HOLD)
            .expect("restored held bag");
        assert_eq!(equipped.objs.get(held).contains.len(), 1);
        assert_eq!(
            equipped
                .objs
                .get(equipped.objs.get(held).contains[0])
                .name
                .as_ref(),
            "brass key"
        );
    }
}

#[test]
fn cannot_take_an_object_without_take_flag() {
    let mut world = TestWorld::new();
    world.objs.get_mut(world.key).obj_flags.wear_flags = WearFlags::empty();
    let output = world.command("get key");
    assert!(output.contains("can't take that"), "{output:?}");
    assert!(world.db.world[0].contents.contains(&world.key));
    assert!(!world.chars.get(world.player).carrying.contains(&world.key));
    assert_eq!(world.objs.get(world.key).carried_by, None);
}

#[test]
fn container_commands_respect_closed_state_and_transfer_contents() {
    let mut world = TestWorld::new();
    let mut bag = ObjData {
        item_number: -1,
        name: Rc::from("canvas bag"),
        short_description: Rc::from("a canvas bag"),
        description: Rc::from("A canvas bag lies here."),
        ..ObjData::default()
    };
    bag.obj_flags.type_flag = ItemType::Container;
    bag.obj_flags.wear_flags = WearFlags::TAKE;
    bag.obj_flags.weight = 1;
    bag.set_obj_val(0, 20);
    bag.set_obj_val(1, CONT_CLOSEABLE | CONT_CLOSED);
    let bag = world.objs.push(bag);
    world.db.obj_to_room(world.objs.get_mut(bag), 0);

    assert!(world.command("get key").contains("You get a brass key"));
    assert!(world.command("get bag").contains("You get a canvas bag"));
    let output = world.command("put key bag");
    assert!(output.contains("open it first"), "{output:?}");
    assert!(world.chars.get(world.player).carrying.contains(&world.key));
    assert!(world.objs.get(bag).contains.is_empty());

    world.objs.get_mut(bag).set_obj_val(1, CONT_CLOSEABLE);
    world.command("put key bag");
    assert!(!world.chars.get(world.player).carrying.contains(&world.key));
    assert!(world.objs.get(bag).contains.contains(&world.key));
    assert_eq!(world.objs.get(world.key).in_obj, Some(bag));
    world.command("get key bag");
    assert!(world.chars.get(world.player).carrying.contains(&world.key));
    assert!(!world.objs.get(bag).contains.contains(&world.key));
    assert_eq!(world.objs.get(world.key).in_obj, None);
}
