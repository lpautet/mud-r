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
    let deadline = Instant::now() + WAIT;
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
