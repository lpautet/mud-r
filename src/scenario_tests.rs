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
        let mut player = CharData::default();
        player.nr = -1;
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
        let mut key = ObjData::default();
        key.item_number = -1;
        key.name = Rc::from("brass key");
        key.short_description = Rc::from("a brass key");
        key.description = Rc::from("A brass key lies here.");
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
    run_isolated_rent_test(false);
}

#[test]
fn nested_container_survives_crash_save_and_reload() {
    run_isolated_rent_test(true);
}

fn run_isolated_rent_test(nested: bool) {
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
        .env("MUD_R_TEST_NESTED", if nested { "1" } else { "0" })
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
    let mut key = ObjData::default();
    key.item_number = 0;
    key.in_room = NOWHERE;
    key.name = Rc::from("brass key");
    key.short_description = Rc::from("a brass key");
    key.description = Rc::from("A brass key lies here.");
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

    let mut ring = ObjData::default();
    ring.item_number = 1;
    ring.in_room = NOWHERE;
    ring.name = Rc::from("silver ring");
    ring.short_description = Rc::from("a silver ring");
    ring.description = Rc::from("A silver ring lies here.");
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
    use crate::objsave::{crash_crashsave, crash_load};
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

    if std::env::var("MUD_R_TEST_NESTED").as_deref() == Ok("1") {
        // Container persistence is a separate case: preserve both the object and
        // its membership after a crash save and reload.
        let mut before = TestWorld::new();
        register_rent_prototypes(&mut before);
        let mut bag = ObjData::default();
        bag.item_number = 2;
        bag.in_room = NOWHERE;
        bag.name = Rc::from("canvas bag");
        bag.short_description = Rc::from("a canvas bag");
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
        let mut proto = ObjData::default();
        proto.item_number = 2;
        proto.in_room = NOWHERE;
        proto.name = Rc::from("canvas bag");
        proto.short_description = Rc::from("a canvas bag");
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
    let mut bag = ObjData::default();
    bag.item_number = -1;
    bag.name = Rc::from("canvas bag");
    bag.short_description = Rc::from("a canvas bag");
    bag.description = Rc::from("A canvas bag lies here.");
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
