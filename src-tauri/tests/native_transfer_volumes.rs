// 실제 드라이브 두 개 사이의 이동. 두 번째 드라이브의 쓸 수 있는 폴더를 ED_CROSS_VOLUME_DIRECTORY에 적고 --ignored로 실행한다.
#![cfg(windows)]
mod common;
use common::Desk;
use every_directory_lib::{dispatch, model::Location, store::Engine};
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, os::windows::fs::OpenOptionsExt, path::PathBuf};

// 임시 폴더의 연결 폴더와, 다른 드라이브에 있는 또 하나의 연결 폴더
struct Two {
    desk: Desk,
    other: tempfile::TempDir,
    to: Value,
}
impl Two {
    fn new(files: &[(&str, &str)], there: &[(&str, &str)]) -> Self {
        let desk = Desk::new(files);
        let place = std::env::var_os("ED_CROSS_VOLUME_DIRECTORY").expect("second writable volume required");
        let other = tempfile::Builder::new().prefix("ed-native-transfer-").tempdir_in(place).unwrap();
        for (path, content) in there {
            let path = other.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        let id = dispatch(&desk.engine, "scan", json!({"absolutePath":other.path()})).unwrap()["id"].clone();
        Self { desk, other, to: json!({"destination":{"rootId":id,"path":""}}) }
    }
    // 두 드라이브의 파일과 폴더. 휴지통은 빼고, 작업 중에 쓰는 숨은 폴더가 남아 있으면 함께 보인다.
    fn look(&self) -> [BTreeMap<String, String>; 2] {
        [self.desk.root.as_path(), self.other.path()].map(|root| {
            let items = walkdir::WalkDir::new(root).min_depth(1).into_iter().filter_entry(|entry| entry.file_name() != ".every-directory-trash");
            items
                .map(|entry| entry.unwrap().into_path())
                .map(|path| (path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"), if path.is_dir() { "/".into() } else { fs::read_to_string(&path).unwrap() }))
                .collect()
        })
    }
    // 다른 프로그램이 연 것처럼 파일을 잠근 채 옮긴다. share는 그 프로그램이 허용하는 일이다(0: 아무것도, 4: 이름 바꾸기와 지우기만).
    fn move_locked(&self, locked: &str, share: u32, paths: &[&str], extra: Value) -> String {
        let file = fs::OpenOptions::new().read(true).share_mode(share).open(self.desk.root.join(locked)).unwrap();
        let error = self.desk.run("move", paths, extra).unwrap_err();
        drop(file);
        error
    }
    fn step(&self, action: &str) {
        self.desk.run(action, &[], json!({})).unwrap_or_else(|error| panic!("{action}: {error}"));
    }
}

// 다른 드라이브로 옮긴 것도 되돌리고 다시 실행할 수 있다. 있던 파일을 바꾼 것도 같다.
#[test]
#[ignore = "requires ED_CROSS_VOLUME_DIRECTORY on a second writable volume"]
fn moves_between_volumes_can_be_undone_and_redone() {
    let two = Two::new(&[("자료/표.txt", "표"), ("자료/속/그림.txt", "그림"), ("메모.txt", "새 메모")], &[("메모.txt", "옛 메모")]);
    let mut extra = two.to.clone();
    extra["conflict"] = json!({"all":"replace"});
    let before = two.look();
    two.desk.run("move", &["자료", "메모.txt"], extra).unwrap();
    let after = two.look();
    assert!(after[0].is_empty() && after[1]["메모.txt"] == "새 메모" && after[1]["자료/속/그림.txt"] == "그림", "{after:?}");
    for _ in 0..2 {
        two.step("undo");
        assert_eq!(two.look(), before);
        two.step("redo");
        assert_eq!(two.look(), after);
    }
}

// 다른 프로그램이 연 파일에서 멈춰도 파일을 하나도 잃지 않고, 실행 취소로 처음으로 돌아간다.
#[test]
#[ignore = "requires ED_CROSS_VOLUME_DIRECTORY on a second writable volume"]
fn a_locked_file_between_volumes_loses_nothing() {
    let two = Two::new(&[("1.txt", "새 1"), ("2.txt", "새 2"), ("자료/1.txt", "하나"), ("자료/2.txt", "둘"), ("자료/속/3.txt", "셋")], &[("1.txt", "옛 1"), ("2.txt", "옛 2")]);
    let before = two.look();
    let mut replace = two.to.clone();
    replace["conflict"] = json!({"all":"replace"});
    // 문서 프로그램처럼 완전히 잠근 파일은 시작할 때 알아채므로 아무것도 옮기지 않는다.
    let error = two.move_locked("2.txt", 0, &["1.txt", "2.txt"], replace.clone());
    println!("바꾸기 전: {error}");
    assert!(error.contains("열려 있습니다: 2.txt"), "{error}");
    assert_eq!(two.look(), before);
    // 읽기만 막은 파일은 복사할 때에야 걸린다. 앞 파일은 이미 바꿨지만, 걸린 파일이 바꾸려던 파일은 그대로 있어야 한다.
    let error = two.move_locked("2.txt", 4, &["1.txt", "2.txt"], replace);
    println!("바꾸는 중: {error}");
    assert!(error.contains("열려 있습니다: 2.txt"), "{error}");
    let now = two.look();
    assert_eq!((now[1]["1.txt"].as_str(), now[1]["2.txt"].as_str(), now[0]["2.txt"].as_str(), now[0].contains_key("1.txt")), ("새 1", "옛 2", "새 2", false));
    assert_eq!(now[1].len(), 2, "{now:?}");
    two.step("undo");
    assert_eq!(two.look(), before);
    // 폴더 안의 파일이 잠겨 있다. 양쪽에 나뉘었더라도 모든 파일이 어느 한쪽에는 온전히 있다.
    let error = two.move_locked("자료/2.txt", 0, &["자료"], two.to.clone());
    println!("폴더: {error}");
    assert!(error.contains("열려 있습니다: 2.txt"), "{error}");
    let now = two.look();
    for (path, content) in [("자료/1.txt", "하나"), ("자료/2.txt", "둘"), ("자료/속/3.txt", "셋")] {
        assert!(now.iter().any(|side| side.get(path).is_some_and(|found| found == content)), "{path}: {now:?}");
    }
    println!("나뉜 모습: {now:?}");
    if now != before {
        two.step("undo");
    }
    assert_eq!(two.look(), before);
}

#[test]
#[ignore = "requires ED_CROSS_VOLUME_DIRECTORY on a second writable volume"]
fn shell_moves_files_and_folders_between_actual_volumes_and_refreshes_both_indexes() {
    let other = PathBuf::from(
        std::env::var_os("ED_CROSS_VOLUME_DIRECTORY").expect("second writable volume required"),
    );
    let origin = tempfile::tempdir().unwrap();
    let destination = tempfile::Builder::new()
        .prefix("ed-native-transfer-")
        .tempdir_in(other)
        .unwrap();
    let files = origin.path().join("files");
    fs::create_dir_all(files.join("문서/빈 폴더")).unwrap();
    fs::write(files.join("문서/보고서.txt"), "nested bytes").unwrap();
    let bytes: Vec<_> = (0..8 * 1024 * 1024).map(|n| (n % 251) as u8).collect();
    fs::write(files.join("binary.dat"), &bytes).unwrap();
    let engine = Engine::new(origin.path().join("data")).unwrap();
    let from = engine.scan(&json!({"absolutePath":files})).unwrap().id;
    let to = engine
        .scan(&json!({"absolutePath":destination.path()}))
        .unwrap()
        .id;
    dispatch(&engine,"operation",json!({"action":"move","entries":[{"rootId":from,"path":"binary.dat"},{"rootId":from,"path":"문서"}],"destination":{"rootId":to,"path":""}})).unwrap();
    assert!(!files.join("binary.dat").exists() && !files.join("문서").exists());
    assert_eq!(
        fs::read(destination.path().join("binary.dat")).unwrap(),
        bytes
    );
    assert_eq!(
        fs::read(destination.path().join("문서/보고서.txt")).unwrap(),
        b"nested bytes"
    );
    assert!(destination.path().join("문서/빈 폴더").is_dir());
    assert!(!files.join(".every-directory-trash").exists());
    assert!(engine
        .list(&Location {
            root_id: from.clone(),
            path: String::new()
        })
        .unwrap()
        .is_empty());
    assert_eq!(
        engine
            .list(&Location {
                root_id: to.clone(),
                path: String::new()
            })
            .unwrap()
            .len(),
        2
    );
    for _ in 0..2 {
        dispatch(&engine,"operation",json!({"action":"copy","entries":[{"rootId":to,"path":"문서"}],"destination":{"rootId":from,"path":""}})).unwrap();
    }
    assert_eq!(
        fs::read(files.join("문서 (1)/보고서.txt")).unwrap(),
        b"nested bytes"
    );
    assert_eq!(
        fs::read(destination.path().join("문서/보고서.txt")).unwrap(),
        b"nested bytes"
    );
    // Prove the roots are different volumes, rather than accidentally exercising rename only.
    let probe = files.join("probe.txt");
    fs::write(&probe, "probe").unwrap();
    use std::os::windows::ffi::OsStrExt;
    let from: Vec<u16> = probe.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = destination
        .path()
        .join("probe.txt")
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    assert_eq!(
        unsafe {
            windows_sys::Win32::Storage::FileSystem::MoveFileExW(from.as_ptr(), to.as_ptr(), 0)
        },
        0
    );
    assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(17));
}
