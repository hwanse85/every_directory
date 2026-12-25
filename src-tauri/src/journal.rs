// 색인 변경 기록(index-journal.jsonl). 큰 색인 파일을 다시 쓰지 않고 바뀐 항목만 한 줄씩 덧붙인다.
use crate::model::{Entry, Root};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    time::Instant,
};

pub(crate) const COMPACT_BYTES: u64 = 4 * 1024 * 1024;

// 한 번에 반영한 변경: 바뀐 연결 폴더 정보, 지운 항목 id, 새로 생기거나 바뀐 항목
#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Mutation {
    pub roots: Vec<Root>,
    pub removed: Vec<String>,
    pub entries: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
struct Record {
    generation: String,
    sequence: u64,
    mutation: Mutation,
}

pub(crate) struct Journal {
    pub generation: String,
    pub sequence: u64,
    pub bytes: u64,
    pub pending: Option<String>,
    pub changed: Instant,
}

impl Journal {
    pub fn empty() -> Self {
        Self { generation: String::new(), sequence: 0, bytes: 0, pending: None, changed: Instant::now() }
    }
    // 저장된 색인(세대·순번) 뒤에 이어진 변경을 모두 합쳐 돌려준다.
    pub fn load(data: &Path, generation: &str, from: u64) -> Result<(Self, Mutation), String> {
        let path = data.join("index-journal.jsonl");
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => vec![],
            Err(error) => return Err(error.to_string()),
        };
        // A crash during append may leave only the last line incomplete.
        let complete = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |p| p + 1);
        let mut sequence = from;
        let mut roots = HashMap::new();
        let mut removed = HashSet::new();
        let mut entries = HashMap::new();
        for line in bytes[..complete]
            .split(|b| *b == b'\n')
            .filter(|line| !line.is_empty())
        {
            let record: Record = serde_json::from_slice(line)
                .map_err(|error| format!("인덱스 변경 기록을 읽을 수 없습니다: {error}"))?;
            if record.generation != generation || record.sequence <= from {
                continue;
            }
            sequence = sequence.max(record.sequence);
            for root in record.mutation.roots {
                roots.insert(root.id.clone(), root);
            }
            for id in record.mutation.removed {
                entries.remove(&id);
                removed.insert(id);
            }
            for entry in record.mutation.entries {
                removed.remove(&entry.id);
                entries.insert(entry.id.clone(), entry);
            }
        }
        if complete != bytes.len() {
            let file = OpenOptions::new()
                .write(true)
                .open(&path)
                .map_err(|error| error.to_string())?;
            file.set_len(complete as u64)
                .and_then(|_| file.sync_all())
                .map_err(|error| error.to_string())?;
        }
        let journal = Self {
            generation: generation.to_owned(),
            sequence,
            bytes: complete as u64,
            pending: None,
            changed: Instant::now(),
        };
        let mutation = Mutation {
            roots: roots.into_values().collect(),
            removed: removed.into_iter().collect(),
            entries: entries.into_values().collect(),
        };
        Ok((journal, mutation))
    }

    // 바뀐 항목을 한 줄 덧붙인다. 색인은 원본 파일에서 다시 만들 수 있고 다음 시작 때 폴더를 다시 읽어 맞추므로,
    // 파일 작업이 느려지지 않게 디스크에 완전히 기록될 때까지 기다리지는 않는다.
    pub fn append(&mut self, data: &Path, mutation: &Mutation) -> Result<(), String> {
        #[derive(Serialize)]
        struct BorrowedRecord<'a> {
            generation: &'a str,
            sequence: u64,
            mutation: &'a Mutation,
        }
        let sequence = self.sequence + 1;
        let mut bytes = serde_json::to_vec(&BorrowedRecord {
            generation: &self.generation,
            sequence,
            mutation,
        })
        .map_err(|e| e.to_string())?;
        bytes.push(b'\n');
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(data.join("index-journal.jsonl"))
            .map_err(|e| e.to_string())?;
        let length = file.metadata().map_err(|e| e.to_string())?.len();
        if let Err(error) = file.write_all(&bytes) {
            file.set_len(length)
                .map_err(|rollback| format!("{error}; 변경 기록 복구 실패: {rollback}"))?;
            return Err(error.to_string());
        }
        self.sequence = sequence;
        self.bytes = length + bytes.len() as u64;
        self.changed = Instant::now();
        Ok(())
    }

    pub fn reset(&mut self, data: &Path, generation: String) {
        self.generation = generation;
        self.sequence = 0;
        self.pending = None;
        // Stale records are also rejected by their generation if truncation fails.
        self.bytes = match OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(data.join("index-journal.jsonl"))
        {
            Ok(file) => {
                let _ = file.sync_all();
                0
            }
            Err(_) => self.bytes,
        };
    }

    pub fn compact(&mut self, data: &Path, sequence: u64) -> Result<(), String> {
        let bytes = fs::read(data.join("index-journal.jsonl")).map_err(|e| e.to_string())?;
        let mut retained = Vec::new();
        for line in bytes.split(|b| *b == b'\n').filter(|line| !line.is_empty()) {
            let record: Record = serde_json::from_slice(line).map_err(|e| e.to_string())?;
            if record.generation == self.generation && record.sequence > sequence {
                retained.extend_from_slice(line);
                retained.push(b'\n');
            }
        }
        let mut temp = tempfile::NamedTempFile::new_in(data).map_err(|e| e.to_string())?;
        temp.write_all(&retained)
            .and_then(|_| temp.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        temp.persist(data.join("index-journal.jsonl"))
            .map_err(|e| e.to_string())?;
        self.bytes = retained.len() as u64;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 파일 하나를 더하는 변경
    fn mutation(name: &str) -> Mutation {
        Mutation {
            roots: vec![Root { id: "root".into(), ..Default::default() }],
            removed: vec![],
            entries: vec![Entry {
                id: format!("root:{name}"),
                root_id: "root".into(),
                name: name.into(),
                path: name.into(),
                parent: String::new(),
                kind: "file".into(),
                extension: "txt".into(),
                size: Some(1),
                modified: 1,
                hidden: false,
                created: None,
                accessed: None,
                readonly: false,
            }],
        }
    }
    // 이어 붙일 변경에 든 파일 이름
    fn names(mutation: &Mutation) -> HashSet<&str> {
        mutation.entries.iter().map(|entry| entry.name.as_str()).collect()
    }

    #[test]
    fn checkpoint_trimming_keeps_records_committed_while_checkpoint_was_written() {
        let temp = tempfile::tempdir().unwrap();
        let (mut journal, empty) = Journal::load(temp.path(), "generation", 0).unwrap();
        assert!(empty.entries.is_empty());
        journal.append(temp.path(), &mutation("first.txt")).unwrap();
        let checkpoint = journal.sequence;
        // A later mutation lands while the earlier snapshot is being serialized.
        journal.append(temp.path(), &mutation("later.txt")).unwrap();
        let (_, both) = Journal::load(temp.path(), "generation", 0).unwrap();
        assert_eq!(names(&both), HashSet::from(["first.txt", "later.txt"]));
        journal.compact(temp.path(), checkpoint).unwrap();
        let (reloaded, pending) = Journal::load(temp.path(), "generation", checkpoint).unwrap();
        assert_eq!(reloaded.sequence, 2);
        assert_eq!(names(&pending), HashSet::from(["later.txt"]));
        assert_eq!(
            fs::read_to_string(temp.path().join("index-journal.jsonl"))
                .unwrap()
                .lines()
                .count(),
            1
        );
        // 다른 세대의 기록은 이어 붙이지 않는다.
        assert!(Journal::load(temp.path(), "other", 0).unwrap().1.entries.is_empty());
    }

    #[test]
    fn complete_corrupt_record_is_reported_instead_of_silently_losing_updates() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join("index-journal.jsonl"), b"{corrupt}\n").unwrap();
        assert!(Journal::load(temp.path(), "generation", 0).is_err());
    }
}
