// 색인 저장 파일(index.bin). 폴더 경로를 한 번만 적는 이진 형식이라 작고 빨리 읽힌다.
// index.json에는 연결 폴더 목록만 남긴다. 시작할 때 탐색창을 먼저 띄우고, 이전 버전으로 돌아가도 연결 폴더가 유지된다.
use crate::{
    model::Root,
    store::DiskIndex,
    table::{Record, Table, STORED},
};
use serde::{Deserialize, Serialize};
use std::{io::Write, path::Path, time::Duration};

const MAGIC: &[u8] = b"EDINDEX1";
pub const FILE: &str = "index.bin";
// 손상된 연결 폴더 목록을 남겨 두는 이름
const DAMAGED: &str = "index-damaged.json";
// 항목을 이만큼씩 묶어 길이와 함께 적는다. 읽을 때 묶음을 나눠 여러 코어로 되살린다.
const BLOCK: usize = 4096;

// 저장 파일에서 읽은 색인. 세대와 순번은 변경 기록(index-journal.jsonl)을 이어 붙일 위치다.
#[derive(Default)]
pub struct Saved {
    pub generation: String,
    pub sequence: u64,
    pub tables: Vec<Table>,
}

// 앞자리 0을 줄인 정수를 적는다.
fn put(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

// 길이와 함께 글자를 적는다.
fn put_text(out: &mut Vec<u8>, value: &str) {
    put(out, value.len() as u64);
    out.extend_from_slice(value.as_bytes());
}

// 색인 표를 바이트로 바꾼다. 항목이 없는 폴더는 적지 않는다.
pub fn encode(tables: &[&Table], generation: &str, sequence: u64) -> Vec<u8> {
    let records: usize = tables.iter().map(|table| table.records.len()).sum();
    let mut out = Vec::with_capacity(1024 + records * 72);
    out.extend_from_slice(MAGIC);
    put_text(&mut out, generation);
    put(&mut out, sequence);
    put(&mut out, tables.len() as u64);
    for table in tables {
        put_text(&mut out, &serde_json::to_string(&table.root).unwrap_or_default());
        // 쓰는 폴더와 그 상위 폴더만 새 번호로 적는다. 상위 폴더가 앞에 있으므로 뒤에서부터 표시한다.
        let mut used = vec![false; table.folders.len()];
        for record in &table.records {
            used[record.folder as usize] = true;
        }
        for i in (1..used.len()).rev() {
            if used[i] {
                used[table.folders[i].parent as usize] = true;
            }
        }
        let mut numbers = vec![0u32; table.folders.len()];
        let mut next = 1;
        for i in 1..used.len() {
            if used[i] {
                numbers[i] = next;
                next += 1;
            }
        }
        put(&mut out, next as u64 - 1);
        for i in (1..used.len()).filter(|i| used[*i]) {
            let folder = &table.folders[i];
            put(&mut out, numbers[folder.parent as usize] as u64);
            put_text(&mut out, crate::table::split(&folder.path).1);
        }
        put(&mut out, table.records.len() as u64);
        for block in table.records.chunks(BLOCK) {
            let start = out.len();
            out.extend_from_slice(&[0; 4]);
            for record in block {
                put(&mut out, numbers[record.folder as usize] as u64);
                out.push(record.flags & STORED);
                put_text(&mut out, &record.name);
                put(&mut out, record.size);
                put(&mut out, record.modified);
                put(&mut out, record.created);
                put(&mut out, record.accessed);
            }
            let length = (out.len() - start - 4) as u32;
            out[start..start + 4].copy_from_slice(&length.to_le_bytes());
        }
    }
    let mut crc = flate2::Crc::new();
    crc.update(&out);
    out.extend_from_slice(&crc.sum().to_le_bytes());
    out
}

// 바이트를 앞에서부터 읽는다. 잘린 파일이면 None을 돌려준다.
struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.bytes.split_at_checked(count)?;
        self.bytes = rest;
        Some(head)
    }
    fn number(&mut self) -> Option<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = self.take(1)?[0];
            value |= ((byte & 0x7f) as u64) << shift;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }
    fn text(&mut self) -> Option<&'a str> {
        let length = self.number()? as usize;
        std::str::from_utf8(self.take(length)?).ok()
    }
    // 표 하나를 읽는다.
    fn table(&mut self) -> Option<Table> {
        let root: Root = serde_json::from_str(self.text()?).ok()?;
        let mut table = Table::new(root);
        for _ in 0..self.number()? {
            let parent = self.number()? as u32;
            let name = self.text()?;
            let base = &table.folders.get(parent as usize)?.path;
            let path = if base.is_empty() { name.to_owned() } else { format!("{base}/{name}") };
            table.add_folder(parent, &path);
        }
        let count = self.number()? as usize;
        let mut blocks = vec![];
        for _ in 0..count.div_ceil(BLOCK) {
            let length = u32::from_le_bytes(self.take(4)?.try_into().ok()?);
            blocks.push(self.take(length as usize)?);
        }
        table.reserve(count.min(blocks.len() * BLOCK));
        // 이름을 비교용 값으로 바꾸는 일이 대부분이라 묶음을 나눠 함께 한다.
        let threads = std::thread::available_parallelism().map_or(1, |count| count.get()).min(8);
        let records = |blocks: &[&[u8]]| blocks.iter().map(|block| Reader { bytes: block }.records()).collect::<Option<Vec<_>>>();
        let parts = std::thread::scope(|scope| {
            let parts: Vec<_> = blocks.chunks(blocks.len().div_ceil(threads).max(1)).map(|part| scope.spawn(move || records(part))).collect();
            parts.into_iter().map(|part| part.join().ok().flatten()).collect::<Option<Vec<_>>>()
        })?;
        for record in parts.into_iter().flatten().flatten() {
            table.folders.get(record.folder as usize)?;
            table.push_record(record);
        }
        table.settle();
        table.root.count = table.records.len();
        (table.records.len() == count).then_some(table)
    }
    // 묶음 하나의 항목을 모두 읽는다.
    fn records(&mut self) -> Option<Vec<Record>> {
        let mut records = Vec::with_capacity(BLOCK);
        while !self.bytes.is_empty() {
            let folder = self.number()? as u32;
            let flags = self.take(1)?[0];
            let name = self.text()?;
            records.push(Record::new(name, folder, flags, self.number()?, self.number()?, self.number()?, self.number()?));
        }
        Some(records)
    }
}

// 저장 파일의 바이트를 색인 표로 되돌린다.
pub fn decode(bytes: &[u8]) -> Result<Saved, String> {
    let damaged = || "색인 저장 파일이 손상되었습니다.".to_string();
    let body = bytes.len().checked_sub(4).ok_or_else(damaged)?;
    let (body, sum) = bytes.split_at(body);
    let mut crc = flate2::Crc::new();
    crc.update(body);
    if crc.sum().to_le_bytes() != sum || !body.starts_with(MAGIC) {
        return Err(damaged());
    }
    let mut reader = Reader { bytes: &body[MAGIC.len()..] };
    (|| {
        let generation = reader.text()?.to_owned();
        let sequence = reader.number()?;
        let count = reader.number()?;
        let tables = (0..count).map(|_| reader.table()).collect::<Option<Vec<_>>>()?;
        Some(Saved { generation, sequence, tables })
    })()
    .ok_or_else(damaged)
}

// 저장된 색인을 읽는다.
pub fn read(data: &Path) -> Result<Saved, String> {
    decode(&std::fs::read(data.join(FILE)).map_err(|e| e.to_string())?)
}

// 항목까지 통째로 든 이전 형식의 index.json을 읽는다. 파일이 없으면(첫 실행) 빈 색인이다.
pub fn read_legacy(data: &Path) -> Result<Saved, String> {
    let bytes = match std::fs::read(data.join("index.json")) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Saved::default()),
        Err(error) => return Err(error.to_string()),
    };
    let disk: DiskIndex = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if disk.format != 1 {
        return Err("지원하지 않는 인덱스 형식입니다.".into());
    }
    drop(bytes);
    let tables = disk.snapshots.into_iter().map(|snapshot| {
        let mut table = Table::new(snapshot.root);
        // 항목은 표에 넣으면서 바로 버려 메모리를 두 배로 쓰지 않는다.
        snapshot.entries.into_iter().for_each(|entry| table.push(&entry));
        table.settle();
        table.root.count = table.records.len();
        table
    });
    Ok(Saved { generation: disk.generation, sequence: disk.sequence, tables: tables.collect() })
}

// 연결 폴더 목록만 담은 index.json. 이전 버전은 항목이 비어 있는 색인으로 읽는다.
#[derive(Serialize, Deserialize)]
struct Listing {
    format: u8,
    storage: String,
    snapshots: Vec<Listed<[u8; 0]>>,
}

#[derive(Serialize, Deserialize)]
struct Listed<Entries> {
    root: Root,
    entries: Entries,
}

// 이전 형식의 index.json에서 연결 폴더 목록만 먼저 읽는다. 항목은 건너뛰므로 전체를 읽는 것보다 훨씬 빠르다.
pub fn legacy_roots(data: &Path) -> Option<Vec<Root>> {
    #[derive(Deserialize)]
    struct Legacy {
        format: u8,
        snapshots: Vec<Listed<serde::de::IgnoredAny>>,
    }
    let legacy: Legacy = serde_json::from_slice(&std::fs::read(data.join("index.json")).ok()?).ok()?;
    (legacy.format == 1).then(|| legacy.snapshots.into_iter().map(|item| item.root).collect())
}

// 색인과 연결 폴더 목록을 저장한다.
pub fn write(data: &Path, bytes: &[u8], roots: Vec<Root>) -> Result<(), String> {
    let mut file = tempfile::NamedTempFile::new_in(data).map_err(|e| e.to_string())?;
    file.write_all(bytes).map_err(|e| e.to_string())?;
    file.as_file().sync_all().map_err(|e| e.to_string())?;
    file.persist(data.join(FILE)).map_err(|e| e.to_string())?;
    write_list(data, roots)
}

// 연결 폴더 목록을 저장한다.
fn write_list(data: &Path, roots: Vec<Root>) -> Result<(), String> {
    let listing = Listing { format: 1, storage: FILE.into(), snapshots: roots.into_iter().map(|root| Listed { root, entries: [] }).collect() };
    crate::store::write_json(&data.join("index.json"), &listing)
}

// 읽을 수 없는 연결 폴더 목록(index.json)을 색인 파일에 함께 적힌 목록으로 되살린다.
// 색인 파일도 못 쓰면 망가진 목록을 따로 남겨 처음 상태로 시작하게 하고, 화면에 알릴 말을 돌려준다.
pub fn repair(data: &Path) -> Option<String> {
    #[derive(Deserialize)]
    struct Kind {
        format: u64,
    }
    let path = data.join("index.json");
    let exists = match std::fs::read(&path) {
        // 나중 버전이 쓴 파일은 망가진 것이 아니므로 그대로 둔다.
        Ok(bytes) if serde_json::from_slice::<Kind>(&bytes).is_ok_and(|kind| kind.format != 1) => return None,
        Ok(_) => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => return None,
    };
    if let Ok(saved) = read(data) {
        let _ = write_list(data, saved.tables.into_iter().map(|table| table.root).collect());
        return None;
    }
    (exists && std::fs::rename(&path, data.join(DAMAGED)).is_ok()).then(|| format!("연결 폴더 목록이 손상되어 처음 상태로 시작했습니다. 연결 폴더를 다시 추가해 주세요. 손상된 파일은 앱 데이터 폴더에 {DAMAGED}으로 남겨 두었습니다."))
}

// index.json이 연결 폴더 목록이면 그 목록을 돌려준다. 이전 형식(항목까지 든 큰 파일)이면 None이다.
pub fn listed_roots(data: &Path) -> Option<Vec<Root>> {
    let path = data.join("index.json");
    // 목록만 든 파일은 작다. 큰 파일은 이전 형식이므로 여기서 읽지 않는다.
    if std::fs::metadata(&path).ok()?.len() > 4 * 1024 * 1024 {
        return None;
    }
    let listing: Listing = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (listing.storage == FILE).then(|| listing.snapshots.into_iter().map(|item| item.root).collect())
}

// 저장하다 중단되어 앱 데이터 폴더에 남은 임시 파일('.tmp'와 영문·숫자 여섯 글자)을 치운다.
// 지금 쓰는 중인 파일을 건드리지 않도록 10분이 지난 것만 지운다.
pub fn remove_leftovers(data: &Path) -> usize {
    let Ok(items) = std::fs::read_dir(data) else { return 0 };
    let mut removed = 0;
    for item in items.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if !name.strip_prefix(".tmp").is_some_and(|rest| rest.len() == 6 && rest.chars().all(|c| c.is_ascii_alphanumeric())) {
            continue;
        }
        let Ok(metadata) = item.metadata() else { continue };
        let expired = metadata.modified().ok().and_then(|time| time.elapsed().ok()).is_some_and(|age| age > Duration::from_secs(600));
        if metadata.is_file() && expired && std::fs::remove_file(item.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Entry;

    // 폴더 두 곳에 항목을 넣은 시험용 표
    fn table() -> Table {
        let mut table = Table::new(Root { id: "r".into(), name: "업무".into(), absolute_path: "/fixture".into(), ..Default::default() });
        for (path, kind, hidden) in [("문서", "directory", false), ("문서/하위/보고서.HWP", "file", false), (".비밀", "directory", true), (".비밀/메모.txt", "file", false), ("루트.txt", "file", false)] {
            let (parent, name) = crate::table::split(path);
            table.push(&Entry { id: format!("r:{path}"), root_id: "r".into(), name: name.into(), path: path.into(), parent: parent.into(), kind: kind.into(), extension: String::new(), size: (kind == "file").then_some(1 << 40), modified: 1_760_000_000_000, hidden, created: Some(1), accessed: None, readonly: path == "루트.txt" });
        }
        table.settle();
        table
    }

    #[test]
    fn saved_index_round_trips_and_rejects_damage() {
        let source = table();
        let bytes = encode(&[&source], "세대", 7);
        let saved = decode(&bytes).unwrap();
        assert_eq!((saved.generation.as_str(), saved.sequence), ("세대", 7));
        let restored = &saved.tables[0];
        let entries = |table: &Table| table.records.iter().map(|record| table.entry(record)).collect::<Vec<_>>();
        assert_eq!(entries(restored), entries(&source));
        assert_eq!((restored.root.name.as_str(), restored.root.count), ("업무", 5));
        let hidden = restored.folder_id(".비밀").unwrap() as usize;
        assert_eq!(restored.folders[hidden].flags, source.folders[source.folder_id(".비밀").unwrap() as usize].flags);
        // 한 바이트라도 바뀌거나 잘리면 읽지 않는다.
        for at in [0, 20, bytes.len() / 2, bytes.len() - 1] {
            let mut broken = bytes.clone();
            broken[at] ^= 1;
            assert!(decode(&broken).is_err());
        }
        assert!(decode(&bytes[..bytes.len() - 9]).is_err());
        assert!(decode(b"").is_err());
    }

    #[test]
    fn large_index_is_restored_in_the_same_order() {
        // 묶음(4,096개)을 여러 개로 나눠 여러 코어로 읽어도 항목과 순서가 그대로다.
        let mut source = Table::new(Root { id: "r".into(), ..Default::default() });
        for n in 0..BLOCK as u64 * 3 + 5 {
            let folder = source.folder(&format!("부서 {}/자료", n % 9));
            source.push_record(Record::new(&format!("보고서 {n}.HWP"), folder, 0, n, n * 3, n, 0));
        }
        let bytes = encode(&[&source, &table()], "g", 0);
        let restored = decode(&bytes).unwrap().tables;
        let entries = |table: &Table| table.records.iter().map(|record| table.entry(record)).collect::<Vec<_>>();
        assert!(entries(&restored[0]) == entries(&source) && entries(&restored[1]) == entries(&table()));
        assert_eq!(restored[0].find("부서 4/자료/보고서 4.HWP").unwrap().lower(), "보고서 4.hwp");
        assert_eq!(restored[0].root.count, BLOCK * 3 + 5);
    }

    #[test]
    fn folder_listing_is_kept_for_startup_and_older_versions() {
        let temp = tempfile::tempdir().unwrap();
        let source = table();
        assert!(listed_roots(temp.path()).is_none());
        write(temp.path(), &encode(&[&source], "g", 0), vec![source.root.clone()]).unwrap();
        assert_eq!(listed_roots(temp.path()).unwrap()[0].id, "r");
        // 이전 버전의 자료형으로도 읽힌다.
        let old: DiskIndex = serde_json::from_slice(&std::fs::read(temp.path().join("index.json")).unwrap()).unwrap();
        assert_eq!((old.format, old.snapshots[0].root.id.as_str(), old.snapshots[0].entries.len()), (1, "r", 0));
        // 이전 버전이 다시 쓴 파일은 목록으로 보지 않는다. 그래도 연결 폴더는 항목보다 먼저 알 수 있다.
        crate::store::write_json(&temp.path().join("index.json"), &old).unwrap();
        assert!(listed_roots(temp.path()).is_none());
        assert_eq!(legacy_roots(temp.path()).unwrap()[0].id, "r");
    }

    #[test]
    fn only_old_interrupted_saves_are_removed() {
        let temp = tempfile::tempdir().unwrap();
        let hour_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
        for name in [".tmpAb12Cd", ".tmpZz9999", ".tmpfile", "quick-access.json", ".tmpAb12Ce"] {
            let file = std::fs::File::create(temp.path().join(name)).unwrap();
            if name != ".tmpAb12Ce" {
                file.set_modified(hour_ago).unwrap();
            }
        }
        std::fs::create_dir(temp.path().join(".tmpFolder")).unwrap();
        assert_eq!(remove_leftovers(temp.path()), 2);
        let mut left: Vec<String> = std::fs::read_dir(temp.path()).unwrap().map(|item| item.unwrap().file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, vec![".tmpAb12Ce", ".tmpFolder", ".tmpfile", "quick-access.json"]);
    }
}
