//! End-to-end login and persistence with disposable data and loopback sockets.
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
const WAIT: Duration = Duration::from_secs(120);

struct World(PathBuf);
impl World {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "mud-r-telnet-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).expect("create isolated world");
        let world = Self(path);
        fs::create_dir(world.data()).unwrap();
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("lib");
        for name in ["world", "text", "misc"] {
            copy_tree(&source.join(name), &world.data().join(name));
        }
        fs::create_dir(world.data().join("etc")).unwrap();
        for directory in ["plrobjs", "plralias"] {
            for bucket in ["A-E", "F-J", "K-O", "P-T", "U-Z", "ZZZ"] {
                fs::create_dir_all(world.data().join(directory).join(bucket)).unwrap();
            }
        }
        world
    }
    fn data(&self) -> PathBuf {
        self.0.join("lib")
    }
}
impl Drop for World {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

struct Server {
    child: Child,
    log_path: PathBuf,
    log_start: usize,
}
impl Server {
    fn start(world: &World, port: u16) -> Self {
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(world.0.join("server.log"))
            .unwrap();
        let log_start = log.metadata().unwrap().len() as usize;
        let child = Command::new(env!("CARGO_BIN_EXE_mudr"))
            .args(["--mini", "--bind", "127.0.0.1", "--dir"])
            .arg(world.data())
            .arg(port.to_string())
            .stdout(Stdio::from(log.try_clone().unwrap()))
            .stderr(Stdio::from(log))
            .spawn()
            .expect("start server");
        Self {
            child,
            log_path: world.0.join("server.log"),
            log_start,
        }
    }
    fn connect(&mut self, port: u16) -> TcpStream {
        let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
        let deadline = Instant::now() + WAIT;
        loop {
            let log = fs::read(&self.log_path).unwrap();
            let current_log = String::from_utf8_lossy(&log[self.log_start..]);
            if let Some(status) = self.child.try_wait().unwrap() {
                panic!("server exited before accepting connections: {status}\n{current_log}");
            }
            if current_log.contains("Entering game loop") {
                let stream = TcpStream::connect_timeout(&address.into(), Duration::from_secs(2))
                    .expect("connect to the isolated server");
                stream
                    .set_read_timeout(Some(Duration::from_secs(1)))
                    .unwrap();
                stream
                    .set_write_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                return stream;
            }
            assert!(
                Instant::now() < deadline,
                "server did not start listening: {current_log}"
            );
            thread::sleep(Duration::from_millis(100));
        }
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

fn find_port() -> u16 {
    for _ in 0..100 {
        let first = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = first.local_addr().unwrap().port();
        if port < u16::MAX && TcpListener::bind((Ipv4Addr::LOCALHOST, port + 1)).is_ok() {
            return port;
        }
    }
    panic!("could not find two adjacent free ports");
}
fn read_until(stream: &mut TcpStream, expected: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(40);
    let mut bytes = Vec::new();
    loop {
        let mut buf = [0; 4096];
        match stream.read(&mut buf) {
            Ok(0) => panic!(
                "server disconnected while waiting for {expected:?}; received {:?}",
                String::from_utf8_lossy(&bytes)
            ),
            Ok(n) => bytes.extend_from_slice(&buf[..n]),
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(err) => panic!("read failed: {err}"),
        }
        let output = String::from_utf8_lossy(&bytes);
        if output.contains(expected) {
            return output.into_owned();
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {expected:?}; received {output:?}"
        );
        assert!(bytes.len() < 1_000_000, "unexpectedly large server output");
    }
}
fn send(stream: &mut TcpStream, input: &str, expected: &str) -> String {
    write!(stream, "{input}\r\n").unwrap();
    read_until(stream, expected)
}
fn create_player(server: &mut Server, port: u16, name: &str) {
    let mut stream = server.connect(port);
    read_until(&mut stream, "By what name");
    send(&mut stream, name, "(Y/N)?");
    send(&mut stream, "y", "password for");
    send(&mut stream, "testpass123", "retype password");
    send(&mut stream, "testpass123", "sex (M/F)");
    send(&mut stream, "m", "Class:");
    send(&mut stream, "w", "PRESS RETURN");
    send(&mut stream, "", "Make your choice");
    send(&mut stream, "1", "> ");
    send(&mut stream, "quit", "Make your choice");
    send(&mut stream, "0", "Goodbye");
}
fn enter_player(server: &mut Server, port: u16, name: &str) -> TcpStream {
    let mut stream = server.connect(port);
    read_until(&mut stream, "By what name");
    send(&mut stream, name, "Password:");
    send(&mut stream, "testpass123", "PRESS RETURN");
    send(&mut stream, "", "Make your choice");
    send(&mut stream, "1", "> ");
    stream
}
fn login_player(server: &mut Server, port: u16, name: &str) {
    let mut stream = enter_player(server, port, name);
    let score = send(&mut stream, "score", "> ");
    assert!(score.contains(name), "unexpected score: {score:?}");
    let exits = send(&mut stream, "exits", "> ");
    assert!(
        exits.contains("Obvious exits"),
        "unexpected exits: {exits:?}"
    );
    send(&mut stream, "quit", "Make your choice");
    send(&mut stream, "0", "Goodbye");
}
fn player_ids(path: &Path) -> Vec<(String, i64)> {
    // The Rust player file is a packed native-endian record. These sizes match
    // CharFileU and its idnum field on the supported x86-64 build.
    const RECORD_SIZE: usize = 1256;
    const ID_OFFSET: usize = 381;
    let bytes = fs::read(path).unwrap();
    assert_eq!(
        bytes.len() % RECORD_SIZE,
        0,
        "unexpected player-file layout"
    );
    bytes
        .as_chunks::<RECORD_SIZE>()
        .0
        .iter()
        .map(|record| {
            let end = record[..21].iter().position(|&b| b == 0).unwrap_or(21);
            let name = String::from_utf8(record[..end].to_vec()).unwrap();
            let id = i64::from_ne_bytes(record[ID_OFFSET..ID_OFFSET + 8].try_into().unwrap());
            (name, id)
        })
        .collect()
}

#[test]
fn two_players_survive_server_restart() {
    let world = World::new();
    let port = find_port();
    {
        let mut server = Server::start(&world, port);
        create_player(&mut server, port, "Testleader");
        create_player(&mut server, port, "Testscout");
    }
    let players = player_ids(&world.data().join("etc/players"));
    assert_eq!(players.len(), 2);
    assert!(players[0].0.eq_ignore_ascii_case("Testleader"));
    assert!(players[1].0.eq_ignore_ascii_case("Testscout"));
    assert!(players[0].1 > 0);
    assert_ne!(players[0].1, players[1].1);
    {
        let mut server = Server::start(&world, port);
        login_player(&mut server, port, "Testleader");
        login_player(&mut server, port, "Testscout");
        let mut leader = enter_player(&mut server, port, "Testleader");
        send(&mut leader, "down", "The Temple Of Midgaard");
        let mut scout = enter_player(&mut server, port, "Testscout");
        let seen = send(&mut scout, "look", "The Temple Of Midgaard");
        assert!(
            seen.contains("Testleader"),
            "players should be in the same room: {seen:?}"
        );
        // An incomplete line must not prevent another player from speaking.
        scout.write_all(b"say split").unwrap();
        send(
            &mut leader,
            "say Ready for input",
            "You say, 'Ready for input'",
        );
        read_until(&mut scout, "Testleader says, 'Ready for input'");
        scout.write_all(b" message\r\n").unwrap();
        read_until(&mut scout, "You say, 'split message'");
        read_until(&mut leader, "Testscout says, 'split message'");

        // The socket path must process editing, controls and dollar escapes.
        scout.write_all(b"say helx\x08lo\r\n").unwrap();
        read_until(&mut scout, "You say, 'hello'");
        read_until(&mut leader, "Testscout says, 'hello'");
        scout.write_all(b"say a\x01b\r\n").unwrap();
        read_until(&mut scout, "You say, 'ab'");
        read_until(&mut leader, "Testscout says, 'ab'");
        send(
            &mut scout,
            "say price $5 and code $n",
            "You say, 'price $5 and code $n'",
        );
        read_until(&mut leader, "Testscout says, 'price $5 and code $n'");

        // Non-ASCII characters are filtered by the current input policy.
        send(&mut scout, "say café", "You say, 'caf'");
        read_until(&mut leader, "Testscout says, 'caf'");
        send(
            &mut leader,
            "say Still connected",
            "You say, 'Still connected'",
        );
        read_until(&mut scout, "Testleader says, 'Still connected'");

        // Telnet negotiation may be split across TCP reads; option 42 is '*'.
        scout.write_all(&[255]).unwrap();
        thread::sleep(Duration::from_millis(300));
        scout.write_all(&[251, 42]).unwrap();
        thread::sleep(Duration::from_millis(300));
        send(
            &mut scout,
            "say negotiation is separate",
            "You say, 'negotiation is separate'",
        );
        read_until(&mut leader, "Testscout says, 'negotiation is separate'");

        // Subnegotiation can contain printable bytes and span multiple reads.
        scout.write_all(b"say before \xff\xfa\x18term\xff").unwrap();
        thread::sleep(Duration::from_millis(300));
        scout.write_all(b"\xffname\xff\xf0after\r\n").unwrap();
        read_until(&mut scout, "You say, 'before after'");
        read_until(&mut leader, "Testscout says, 'before after'");

        // A multibyte character split across reads must not discard the line.
        scout.write_all(b"say split caf\xc3").unwrap();
        thread::sleep(Duration::from_millis(300));
        scout.write_all(b"\xa9\r\n").unwrap();
        read_until(&mut scout, "You say, 'split caf'");
        read_until(&mut leader, "Testscout says, 'split caf'");

        // Multiple commands in one socket read must retain their own boundaries.
        scout.write_all(b"say first\r\nsay second\r\n").unwrap();
        let output = read_until(&mut scout, "You say, 'second'");
        assert!(output.contains("You say, 'first'"), "{output:?}");
        let output = read_until(&mut leader, "Testscout says, 'second'");
        assert!(output.contains("Testscout says, 'first'"), "{output:?}");

        // A line longer than the command limit must not stop either player.
        let long_line = format!("say {}", "x".repeat(400));
        send(&mut scout, &long_line, "You say, '");
        read_until(&mut leader, "Testscout says, '");
        send(&mut leader, "say Still here", "You say, 'Still here'");
        read_until(&mut scout, "Testleader says, 'Still here'");
        send(&mut scout, "score", "You are ");

        send(
            &mut scout,
            "say Greetings, friend!",
            "You say, 'Greetings, friend!'",
        );
        read_until(&mut leader, "Testscout says, 'Greetings, friend!'");
        send(&mut leader, "load obj 3009", "You create a waybread.");
        send(&mut scout, "get waybread", "You get a waybread.");
        send(
            &mut scout,
            "give waybread testleader",
            "You give a waybread to Testleader.",
        );
        read_until(&mut leader, "Testscout gives you a waybread.");
        let inventory = send(&mut leader, "inventory", "a waybread");
        assert!(inventory.contains("You are carrying"), "{inventory:?}");
        let inventory = send(&mut scout, "inventory", "You are carrying");
        assert!(!inventory.contains("waybread"), "{inventory:?}");

        // An oversized unterminated line should close only its own connection.
        let mut malformed = server.connect(port);
        read_until(&mut malformed, "By what name");
        malformed.write_all(&vec![b'x'; 1024]).unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let mut buf = [0; 1024];
            match malformed.read(&mut buf) {
                Ok(0) => break,
                Ok(_) => {}
                Err(err) if err.kind() == std::io::ErrorKind::ConnectionReset => break,
                Err(err)
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(err) => panic!("reading oversized-input connection: {err}"),
            }
            assert!(
                Instant::now() < deadline,
                "oversized input was not disconnected"
            );
        }
        send(
            &mut scout,
            "say Still connected",
            "You say, 'Still connected'",
        );
        read_until(&mut leader, "Testscout says, 'Still connected'");
        send(&mut scout, "quit", "Make your choice");
        send(&mut scout, "0", "Goodbye");
        send(&mut leader, "quit", "Make your choice");
        send(&mut leader, "0", "Goodbye");
    }
    assert_eq!(player_ids(&world.data().join("etc/players")), players);
    let log = fs::read_to_string(world.0.join("server.log")).unwrap();
    assert!(!log.contains("init_char: Character"), "{log}");
    assert!(!log.contains("panicked at"), "{log}");
}

#[test]
fn login_idle_timeout_respects_real_time() {
    let world = World::new();
    let port = find_port();
    let mut server = Server::start(&world, port);
    let mut stream = server.connect(port);
    read_until(&mut stream, "By what name");
    let start = Instant::now();
    read_until(&mut stream, "Timed out... goodbye.");
    let elapsed = start.elapsed();
    println!("login timeout after {elapsed:?}");
    assert!(
        elapsed >= Duration::from_secs(14),
        "login timed out too early: {elapsed:?}"
    );
}

fn websocket_read_until(ws: &mut tungstenite::WebSocket<TcpStream>, expected: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(40);
    let mut output = String::new();
    loop {
        match ws.read() {
            Ok(tungstenite::Message::Text(text)) => output.push_str(&text),
            Ok(tungstenite::Message::Close(frame)) => {
                panic!("WebSocket closed before {expected:?}: {frame:?}; received {output:?}")
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(err))
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(err) => {
                panic!("WebSocket read failed before {expected:?}: {err}; received {output:?}")
            }
        }
        if output.contains(expected) {
            return output;
        }
        assert!(
            Instant::now() < deadline,
            "WebSocket timed out waiting for {expected:?}; received {output:?}"
        );
        assert!(
            output.len() < 1_000_000,
            "unexpectedly large WebSocket output"
        );
    }
}
fn websocket_send(
    ws: &mut tungstenite::WebSocket<TcpStream>,
    input: &str,
    expected: &str,
) -> String {
    ws.send(tungstenite::Message::Text(format!("{input}\n").into()))
        .unwrap();
    websocket_read_until(ws, expected)
}

fn websocket_enter_player(
    server: &mut Server,
    port: u16,
    name: &str,
) -> tungstenite::WebSocket<TcpStream> {
    let stream = server.connect(port + 1);
    let url = format!("ws://127.0.0.1:{}/", port + 1);
    let (mut ws, _) = tungstenite::client(url.as_str(), stream).expect("WebSocket handshake");
    websocket_read_until(&mut ws, "By what name");
    websocket_send(&mut ws, name, "Password:");
    websocket_send(&mut ws, "testpass123", "PRESS RETURN");
    websocket_send(&mut ws, "", "Make your choice");
    websocket_send(&mut ws, "1", "> ");
    ws
}

#[test]
fn websocket_player_can_log_in_and_use_commands() {
    let world = World::new();
    let port = find_port();
    let mut server = Server::start(&world, port);
    create_player(&mut server, port, "Webtester");
    let mut ws = websocket_enter_player(&mut server, port, "Webtester");
    let score = websocket_send(&mut ws, "score", "You are ");
    assert!(score.contains("Webtester"), "{score:?}");
    websocket_send(&mut ws, "exits", "Obvious exits");
    websocket_send(&mut ws, "say WebSocket works", "You say, 'WebSocket works'");
    ws.send(tungstenite::Message::Text("say split".into()))
        .unwrap();
    thread::sleep(Duration::from_millis(300));
    ws.send(tungstenite::Message::Text(" message\n".into()))
        .unwrap();
    websocket_read_until(&mut ws, "You say, 'split message'");
    ws.send(tungstenite::Message::Text("say first\nsay second\n".into()))
        .unwrap();
    let output = websocket_read_until(&mut ws, "You say, 'second'");
    assert!(output.contains("You say, 'first'"), "{output:?}");
    websocket_send(&mut ws, "say café", "You say, 'caf'");
    websocket_send(&mut ws, "quit", "Make your choice");
    websocket_send(&mut ws, "0", "Goodbye");
}

#[test]
fn abrupt_telnet_disconnect_releases_playing_descriptor() {
    let world = World::new();
    let port = find_port();
    let mut server = Server::start(&world, port);
    create_player(&mut server, port, "Testdrop");
    let mut stream = enter_player(&mut server, port, "Testdrop");
    send(
        &mut stream,
        "title Keeper of the Gate",
        "Keeper of the Gate",
    );
    send(&mut stream, "load obj 3009", "You create a waybread.");
    send(&mut stream, "get waybread", "You get a waybread.");
    drop(stream);
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let log = fs::read_to_string(world.0.join("server.log")).unwrap();
        if log.contains("Closing link to: Testdrop.") {
            break;
        }
        assert!(
            server.child.try_wait().unwrap().is_none(),
            "server exited: {log}"
        );
        assert!(
            Instant::now() < deadline,
            "dropped connection was not closed: {log}"
        );
        thread::sleep(Duration::from_millis(100));
    }
    let record = fs::read(world.data().join("etc/players")).unwrap();
    let title = String::from_utf8_lossy(&record[261..342]);
    assert!(
        title.contains("Keeper of the Gate"),
        "title was not saved on disconnect: {title:?}"
    );
    let mut other = server.connect(port);
    read_until(&mut other, "By what name");
    send(&mut other, "Testdrop", "Password:");
    send(&mut other, "testpass123", "Reconnecting.");
    let score = send(&mut other, "score", "Testdrop");
    assert!(score.contains("level"), "{score:?}");
    drop(other);
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let log = fs::read_to_string(world.0.join("server.log")).unwrap();
        if log.matches("Closing link to: Testdrop.").count() >= 2 {
            break;
        }
        assert!(
            server.child.try_wait().unwrap().is_none(),
            "server exited: {log}"
        );
        assert!(
            Instant::now() < deadline,
            "second disconnect was not closed: {log}"
        );
        thread::sleep(Duration::from_millis(100));
    }
    drop(server);
    let mut server = Server::start(&world, port);
    let mut after_restart = enter_player(&mut server, port, "Testdrop");
    let inventory = send(&mut after_restart, "inventory", "You are carrying");
    assert_eq!(
        inventory.matches("waybread").count(),
        1,
        "item should be restored once: {inventory:?}"
    );
    send(&mut after_restart, "drop waybread", "You drop a waybread.");
    drop(after_restart);
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let log = fs::read_to_string(world.0.join("server.log")).unwrap();
        if log.matches("Closing link to: Testdrop.").count() >= 3 {
            break;
        }
        assert!(
            server.child.try_wait().unwrap().is_none(),
            "server exited: {log}"
        );
        assert!(
            Instant::now() < deadline,
            "third disconnect was not closed: {log}"
        );
        thread::sleep(Duration::from_millis(100));
    }
    drop(server);
    let mut server = Server::start(&world, port);
    let mut after_drop = enter_player(&mut server, port, "Testdrop");
    let inventory = send(&mut after_drop, "inventory", "You are carrying");
    assert!(
        !inventory.contains("waybread"),
        "dropped item reappeared: {inventory:?}"
    );
    send(&mut after_drop, "quit", "Make your choice");
    send(&mut after_drop, "0", "Goodbye");
}

#[test]
fn websocket_close_releases_playing_descriptor() {
    let world = World::new();
    let port = find_port();
    let mut server = Server::start(&world, port);
    create_player(&mut server, port, "Webdrop");
    let mut ws = websocket_enter_player(&mut server, port, "Webdrop");
    websocket_send(&mut ws, "title Keeper of the Web", "Keeper of the Web");
    ws.close(None).unwrap();
    drop(ws);
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let log = fs::read_to_string(world.0.join("server.log")).unwrap();
        if log.contains("Closing link to: Webdrop.") {
            break;
        }
        assert!(
            server.child.try_wait().unwrap().is_none(),
            "server exited: {log}"
        );
        assert!(
            Instant::now() < deadline,
            "closed WebSocket was not released: {log}"
        );
        thread::sleep(Duration::from_millis(100));
    }
    let record = fs::read(world.data().join("etc/players")).unwrap();
    let title = String::from_utf8_lossy(&record[261..342]);
    assert!(
        title.contains("Keeper of the Web"),
        "title was not saved on disconnect: {title:?}"
    );
    let mut other = server.connect(port);
    read_until(&mut other, "By what name");
    send(&mut other, "Webdrop", "Password:");
    send(&mut other, "testpass123", "Reconnecting.");
    send(&mut other, "score", "Webdrop");
    send(&mut other, "quit", "Make your choice");
    send(&mut other, "0", "Goodbye");
}

#[test]
fn equipped_item_survives_disconnect_and_restart() {
    let world = World::new();
    let port = find_port();
    let mut server = Server::start(&world, port);
    create_player(&mut server, port, "Testgear");
    let mut player = enter_player(&mut server, port, "Testgear");
    send(&mut player, "load obj 1", "You create a pair of wings.");
    send(&mut player, "get wings", "You get a pair of wings.");
    send(&mut player, "save", "Saving Testgear and aliases.");
    let save_path = world.data().join("plrobjs/P-T/testgear.objs");
    let carried_save = fs::read(&save_path).expect("inventory save exists");
    send(&mut player, "wear wings", "a pair of wings");
    let equipment = send(&mut player, "equipment", "<worn on head>");
    assert!(equipment.contains("a pair of wings"), "{equipment:?}");
    drop(player);
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let log = fs::read_to_string(world.0.join("server.log")).unwrap();
        if log.contains("Closing link to: Testgear.") {
            break;
        }
        assert!(
            server.child.try_wait().unwrap().is_none(),
            "server exited: {log}"
        );
        assert!(
            Instant::now() < deadline,
            "disconnect was not handled: {log}"
        );
        thread::sleep(Duration::from_millis(100));
    }
    let equipped_save = fs::read(&save_path).expect("disconnect save exists");
    assert_ne!(
        equipped_save, carried_save,
        "disconnect should update the saved item location"
    );
    drop(server);
    let mut server = Server::start(&world, port);
    let mut restored = enter_player(&mut server, port, "Testgear");
    let equipment = send(&mut restored, "equipment", "<worn on head>");
    assert!(equipment.contains("a pair of wings"), "{equipment:?}");
    let inventory = send(&mut restored, "inventory", "You are carrying");
    assert!(!inventory.contains("wings"), "{inventory:?}");
    send(&mut restored, "save", "Saving Testgear and aliases.");
    send(
        &mut restored,
        "remove wings",
        "You stop using a pair of wings.",
    );
    drop(restored);
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let log = fs::read_to_string(world.0.join("server.log")).unwrap();
        if log.matches("Closing link to: Testgear.").count() >= 2 {
            break;
        }
        assert!(
            server.child.try_wait().unwrap().is_none(),
            "server exited: {log}"
        );
        assert!(
            Instant::now() < deadline,
            "second disconnect was not handled: {log}"
        );
        thread::sleep(Duration::from_millis(100));
    }
    drop(server);
    let mut server = Server::start(&world, port);
    let mut after_remove = enter_player(&mut server, port, "Testgear");
    let equipment = send(&mut after_remove, "equipment", "You are using");
    assert!(!equipment.contains("wings"), "{equipment:?}");
    let inventory = send(&mut after_remove, "inventory", "a pair of wings");
    assert_eq!(
        inventory.matches("a pair of wings").count(),
        1,
        "{inventory:?}"
    );
    send(&mut after_remove, "quit", "Make your choice");
    send(&mut after_remove, "0", "Goodbye");
}
