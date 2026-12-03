//! Small, isolated gameplay scenarios driven through the real command interpreter.
use super::*;
use crate::db::{save_char, store_to_char};
use crate::depot::{CharId, ObjId};
use std::fs::{self, File, OpenOptions};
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
fn database_cleanup_handles_mobile_prototype_effects() {
    run_isolated_rent_test("cleanup_effects");
}

#[test]
fn missing_rent_file_leaves_player_unchanged() {
    run_isolated_rent_test("missing");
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
