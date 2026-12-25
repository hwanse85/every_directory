// 연결 폴더 하나의 색인 표.
// 폴더 경로는 폴더 표에 한 번만 두고, 항목은 폴더 번호와 이름만 갖는다. 화면에 보낼 때만 Entry로 펼친다.
use crate::{
    model::{Entry, Root},
    search::{normalize, split_consonants},
    visibility,
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};

// 항목과 폴더에 붙이는 표시
pub const DIRECTORY: u8 = 1;
pub const HIDDEN: u8 = 2;
pub const READONLY: u8 = 4;
pub const DOTTED: u8 = 8;
pub const TEMPORARY: u8 = 16;
pub const RECYCLED: u8 = 32;
// 파일에서 읽은 표시. 나머지는 이름에서 다시 구한다.
pub const STORED: u8 = DIRECTORY | HIDDEN | READONLY;
// 같은 폴더의 항목을 잇는 사슬의 끝
const END: u32 = u32::MAX;

// 글자 하나를 64칸 가운데 한 칸으로 바꾼다: 영문 26, 숫자 10, 초성 19, 그 밖의 글자 9칸.
// 폴더 구분 기호(/)는 이름과 폴더 사이에 나중에 붙으므로 세지 않는다.
fn letter_bit(c: char) -> u64 {
    const INITIALS: &str = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ";
    let code = c as u32;
    match c {
        '/' => 0,
        'a'..='z' => 1 << (code - 'a' as u32),
        '0'..='9' => 1 << (26 + code - '0' as u32),
        '가'..='힣' => 1 << (36 + (code - 0xac00) / 588),
        // 겹자음(ㄳ 등)은 두 초성(ㄱㅅ)으로 나눠 찾으므로 두 칸에 표시한다.
        'ㄱ'..='ㅎ' => split_consonants(&c.to_string()).chars().filter_map(|c| INITIALS.chars().position(|initial| initial == c)).fold(0, |bits, index| bits | 1 << (36 + index)),
        _ => 1 << (55 + code % 9),
    }
}

// 소문자로 통일한 글자들의 표시를 모은다. 검색어의 표시가 모두 들어 있는 이름만 자세히 비교하면 된다.
pub fn letters(value: &str) -> u64 {
    value.chars().fold(0, |bits, c| bits | letter_bit(c))
}

// 이름에서 확장자를 구한다. 점으로 시작하는 이름(.gitignore)은 확장자가 없다.
pub fn extension(name: &str) -> &str {
    match name.rfind('.') {
        Some(at) if at > 0 => &name[at + 1..],
        _ => "",
    }
}

// 상대 경로를 폴더와 이름으로 나눈다.
pub fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

// 원래 글자와 같으면 따로 두지 않는 소문자 이름
fn lower(value: &str) -> Option<Box<str>> {
    let lower = normalize(value);
    (lower != value).then(|| lower.into())
}

// 이름만 보고 붙이는 표시
fn name_flags(name: &str) -> u8 {
    let mut flags = 0;
    if name.starts_with('.') && name != "." && name != ".." {
        flags |= DOTTED;
    }
    if visibility::recycle(name) {
        flags |= RECYCLED;
    }
    flags
}

// 폴더 하나. 상위 폴더가 항상 앞 번호를 갖는다.
pub struct Folder {
    pub path: Arc<str>,
    lower: Option<Box<str>>,
    pub parent: u32,
    pub letters: u64,
    // 이 폴더와 상위 폴더의 표시를 합친 값
    pub flags: u8,
    // 이 폴더에 바로 든 항목 하나의 번호. 나머지는 Table의 links로 잇는다.
    first: u32,
}

impl Folder {
    // 비교용 소문자 경로
    pub fn lower(&self) -> &str {
        self.lower.as_deref().unwrap_or(&self.path)
    }
}

// 파일 또는 폴더 항목 하나. 시각은 0이면 모르는 값이다.
#[derive(Clone)]
pub struct Record {
    pub name: Box<str>,
    lower: Option<Box<str>>,
    pub letters: u64,
    pub size: u64,
    pub modified: u64,
    pub created: u64,
    pub accessed: u64,
    pub folder: u32,
    pub flags: u8,
}

impl Record {
    // 이름에서 비교용 값과 표시를 구해 항목을 만든다.
    pub fn new(name: &str, folder: u32, stored: u8, size: u64, modified: u64, created: u64, accessed: u64) -> Self {
        let lower = lower(name);
        let letters = letters(lower.as_deref().unwrap_or(name));
        let temporary = if visibility::temporary(name) { TEMPORARY } else { 0 };
        Self { name: name.into(), lower, letters, size, modified, created, accessed, folder, flags: stored & STORED | name_flags(name) | temporary }
    }
    // 비교용 소문자 이름
    pub fn lower(&self) -> &str {
        self.lower.as_deref().unwrap_or(&self.name)
    }
    pub fn directory(&self) -> bool {
        self.flags & DIRECTORY != 0
    }
    // 소문자 확장자. 폴더는 비어 있다.
    pub fn extension(&self) -> &str {
        if self.directory() { "" } else { extension(self.lower()) }
    }
    // 접근 시각만 바뀐 것은 색인 변경으로 보지 않는다(탐색 중 결과 페이지가 무효가 되지 않게).
    fn same(&self, other: &Self) -> bool {
        (self.flags, self.size, self.modified, self.created) == (other.flags, other.size, other.modified, other.created)
    }
}

pub struct Table {
    pub root: Root,
    pub folders: Vec<Folder>,
    pub records: Vec<Record>,
    // 항목마다 같은 폴더에 든 (앞, 뒤) 항목의 번호. 파일 하나가 바뀔 때 그 폴더만 보면 된다.
    links: Vec<(u32, u32)>,
    ids: HashMap<Arc<str>, u32>,
    // 숨김 속성이 있는 폴더의 경로. 그 아래 항목도 숨김으로 본다.
    hidden: HashSet<Box<str>>,
    // 숨김 폴더가 바뀌어 폴더 표시를 다시 구해야 하는지
    stale: bool,
}

impl Table {
    // 빈 표를 만든다. 0번 폴더는 연결 폴더 자신이다.
    pub fn new(root: Root) -> Self {
        let top = Folder { path: "".into(), lower: None, parent: 0, letters: 0, flags: 0, first: END };
        let ids = HashMap::from([(top.path.clone(), 0)]);
        Self { root, folders: vec![top], records: vec![], links: vec![], ids, hidden: HashSet::new(), stale: false }
    }

    // 폴더 경로의 번호를 구한다. 없으면 상위 폴더부터 만든다.
    pub fn folder(&mut self, path: &str) -> u32 {
        if let Some(id) = self.ids.get(path) {
            return *id;
        }
        let parent = self.folder(split(path).0);
        self.add_folder(parent, path)
    }

    // 상위 폴더 번호를 아는 새 폴더를 표에 넣는다.
    pub fn add_folder(&mut self, parent: u32, path: &str) -> u32 {
        let id = self.folders.len() as u32;
        let path: Arc<str> = path.into();
        let lower = lower(&path);
        let letters = letters(lower.as_deref().unwrap_or(&path));
        let flags = self.folder_flags(parent, &path);
        self.folders.push(Folder { path: path.clone(), lower, parent, letters, flags, first: END });
        self.ids.insert(path, id);
        id
    }

    // 폴더 자신의 이름·숨김 속성과 상위 폴더의 표시를 합친다.
    fn folder_flags(&self, parent: u32, path: &str) -> u8 {
        let hidden = if self.hidden.contains(path) { HIDDEN } else { 0 };
        self.folders[parent as usize].flags | name_flags(split(path).1) | hidden
    }

    // 폴더를 찾는다(새로 만들지 않는다).
    pub fn folder_id(&self, path: &str) -> Option<u32> {
        self.ids.get(path).copied()
    }

    // 화면·파일 순회에서 온 항목을 표에 맞게 줄인다.
    fn compact(&mut self, entry: &Entry) -> Record {
        let (parent, name) = split(&entry.path);
        let folder = self.folder(parent);
        let stored = if entry.kind == "directory" { DIRECTORY } else { 0 }
            | if entry.hidden { HIDDEN } else { 0 }
            | if entry.readonly { READONLY } else { 0 };
        Record::new(name, folder, stored, entry.size.unwrap_or(0), entry.modified, entry.created.unwrap_or(0), entry.accessed.unwrap_or(0))
    }

    // 더할 항목 수를 알 때 자리를 미리 잡는다.
    pub fn reserve(&mut self, count: usize) {
        self.records.reserve_exact(count);
        self.links.reserve_exact(count);
    }

    // 항목 하나를 더한다. 여러 개를 더한 뒤에는 settle을 부른다.
    pub fn push(&mut self, entry: &Entry) {
        let record = self.compact(entry);
        self.push_record(record);
    }

    // 만들어 둔 항목을 더하고 같은 폴더의 항목들 앞에 잇는다.
    pub fn push_record(&mut self, record: Record) {
        self.track_hidden(&record, true);
        let at = self.records.len() as u32;
        let first = std::mem::replace(&mut self.folders[record.folder as usize].first, at);
        if first != END {
            self.links[first as usize].0 = at;
        }
        self.links.push((END, first));
        self.records.push(record);
    }

    // 항목 하나를 빼고, 마지막 항목을 빈자리로 옮긴다.
    fn remove_record(&mut self, at: usize) {
        let (before, after) = self.links[at];
        self.relink(at, after, before);
        let last = self.records.len() - 1;
        if at != last {
            self.relink(last, at as u32, at as u32);
        }
        self.links.swap_remove(at);
        let old = self.records.swap_remove(at);
        self.track_hidden(&old, false);
    }

    // 사슬에서 항목 at을 가리키던 앞 항목은 next를, 뒤 항목은 previous를 가리키게 한다.
    fn relink(&mut self, at: usize, next: u32, previous: u32) {
        let (before, after) = self.links[at];
        match before {
            END => self.folders[self.records[at].folder as usize].first = next,
            before => self.links[before as usize].1 = next,
        }
        if after != END {
            self.links[after as usize].0 = previous;
        }
    }

    // 폴더에 바로 든 항목의 번호들
    fn children(&self, folder: u32) -> impl Iterator<Item = usize> + '_ {
        let index = |at: u32| (at != END).then_some(at as usize);
        std::iter::successors(index(self.folders[folder as usize].first), move |at| index(self.links[*at].1))
    }

    // 숨김 폴더 목록을 맞춘다.
    fn track_hidden(&mut self, record: &Record, present: bool) {
        if record.flags & (DIRECTORY | HIDDEN) != DIRECTORY | HIDDEN {
            return;
        }
        let path: Box<str> = self.path(record).into();
        // 아직 폴더 표에 없는 폴더는 나중에 만들 때 표시를 구한다.
        self.stale |= self.ids.contains_key(&*path);
        if present {
            self.hidden.insert(path);
        } else {
            self.hidden.remove(&path);
        }
    }

    // 숨김 폴더가 바뀌었으면 모든 폴더의 표시를 다시 구한다(상위 폴더가 앞에 있어 한 번만 훑는다).
    pub fn settle(&mut self) {
        if !std::mem::take(&mut self.stale) {
            return;
        }
        for i in 1..self.folders.len() {
            let (parent, path) = (self.folders[i].parent, self.folders[i].path.clone());
            self.folders[i].flags = self.folder_flags(parent, &path);
        }
    }

    // 항목의 상대 경로
    pub fn path(&self, record: &Record) -> String {
        let folder = &self.folders[record.folder as usize].path;
        if folder.is_empty() { record.name.to_string() } else { format!("{folder}/{}", record.name) }
    }

    // 항목의 실제 파일 경로
    pub fn file(&self, record: &Record) -> PathBuf {
        PathBuf::from(&self.root.absolute_path).join(self.path(record))
    }

    // 항목의 고유 번호(연결 폴더 id:상대 경로)
    pub fn id(&self, record: &Record) -> String {
        format!("{}:{}", self.root.id, self.path(record))
    }

    // 화면에 보낼 항목으로 펼친다.
    pub fn entry(&self, record: &Record) -> Entry {
        let path = self.path(record);
        Entry {
            id: format!("{}:{path}", self.root.id),
            root_id: self.root.id.clone(),
            name: record.name.to_string(),
            parent: self.folders[record.folder as usize].path.to_string(),
            path,
            kind: if record.directory() { "directory" } else { "file" }.into(),
            extension: record.extension().into(),
            size: (!record.directory()).then_some(record.size),
            modified: record.modified,
            hidden: record.flags & HIDDEN != 0,
            created: (record.created > 0).then_some(record.created),
            accessed: (record.accessed > 0).then_some(record.accessed),
            readonly: record.flags & READONLY != 0,
        }
    }

    // 상대 경로의 항목을 찾는다.
    pub fn find(&self, path: &str) -> Option<&Record> {
        let (parent, name) = split(path);
        self.children(self.folder_id(parent)?).map(|at| &self.records[at]).find(|record| &*record.name == name)
    }

    // 폴더마다 주어진 폴더들의 안쪽인지 표시한다.
    pub fn inside(&self, paths: &[&str]) -> Vec<bool> {
        let tops: HashSet<u32> = paths.iter().filter_map(|path| self.folder_id(path)).collect();
        let mut inside = vec![false; self.folders.len()];
        for (i, folder) in self.folders.iter().enumerate() {
            inside[i] = tops.contains(&(i as u32)) || (i > 0 && inside[folder.parent as usize]);
        }
        inside
    }

    // 경로 목록을 폴더 번호별 이름 묶음으로 바꾼다. 표에 없는 폴더의 경로는 뺀다.
    fn by_folder<'a>(&self, paths: impl Iterator<Item = &'a str>) -> HashMap<u32, HashSet<&'a str>> {
        let mut names: HashMap<u32, HashSet<&str>> = HashMap::new();
        for path in paths {
            let (parent, name) = split(path);
            if let Some(folder) = self.folder_id(parent) {
                names.entry(folder).or_default().insert(name);
            }
        }
        names
    }

    // 바뀐 경로만 다시 읽은 표와 비교해 (지운 항목 경로, 새로 생기거나 바뀐 항목)을 구한다.
    pub fn diff(&self, changed: &[String], fresh: &Table) -> (Vec<String>, Vec<Entry>) {
        let paths: Vec<&str> = changed.iter().map(String::as_str).collect();
        let inside = self.inside(&paths);
        // 바뀐 경로 자신(파일이거나 폴더 항목)은 상위 폴더 안에서 이름으로 찾는다.
        let targets = self.by_folder(paths.iter().copied().filter(|path| !path.is_empty()));
        let mut incoming: HashMap<u32, HashMap<&str, &Record>> = HashMap::new();
        let mut entries = vec![];
        for record in &fresh.records {
            match self.folder_id(&fresh.folders[record.folder as usize].path) {
                Some(folder) => {
                    incoming.entry(folder).or_default().insert(&record.name, record);
                }
                None => entries.push(fresh.entry(record)),
            }
        }
        let mut removed = vec![];
        let below = (0..self.folders.len() as u32).filter(|folder| inside[*folder as usize]).flat_map(|folder| self.children(folder));
        let named = targets.iter().filter(|(folder, _)| !inside[**folder as usize]).flat_map(|(folder, names)| self.children(*folder).filter(|at| names.contains(&*self.records[*at].name)));
        for record in below.chain(named).map(|at| &self.records[at]) {
            match incoming.get_mut(&record.folder).and_then(|names| names.remove(&*record.name)) {
                Some(next) if next.same(record) => {}
                Some(next) => entries.push(fresh.entry(next)),
                None => removed.push(self.path(record)),
            }
        }
        entries.extend(incoming.into_values().flat_map(HashMap::into_values).map(|record| fresh.entry(record)));
        (removed, entries)
    }

    // 지운 경로를 빼고, 새 항목을 넣거나 같은 경로의 항목을 바꾼다.
    pub fn update<'a>(&mut self, removed: impl Iterator<Item = &'a str>, entries: &[Entry]) {
        let removed = self.by_folder(removed);
        let mut incoming: HashMap<u32, HashMap<Box<str>, Record>> = HashMap::new();
        for entry in entries {
            let record = self.compact(entry);
            incoming.entry(record.folder).or_default().insert(record.name.clone(), record);
        }
        let touched: HashSet<u32> = removed.keys().chain(incoming.keys()).copied().collect();
        let mut gone = vec![];
        for i in touched.into_iter().flat_map(|folder| self.children(folder)).collect::<Vec<_>>() {
            let folder = self.records[i].folder;
            if let Some(next) = incoming.get_mut(&folder).and_then(|names| names.remove(&*self.records[i].name)) {
                let old = std::mem::replace(&mut self.records[i], next);
                self.track_hidden(&old, false);
                self.track_hidden(&self.records[i].clone(), true);
            } else if removed.get(&folder).is_some_and(|names| names.contains(&*self.records[i].name)) {
                gone.push(i);
            }
        }
        // 뒤에서부터 빼야 남은 번호가 그대로다.
        gone.sort_unstable();
        gone.into_iter().rev().for_each(|at| self.remove_record(at));
        for record in incoming.into_values().flat_map(HashMap::into_values) {
            self.push_record(record);
        }
        self.settle();
        self.root.count = self.records.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 경로와 종류만 정한 시험 항목
    fn entry(path: &str, directory: bool, hidden: bool) -> Entry {
        let (parent, name) = split(path);
        Entry {
            id: format!("r:{path}"),
            root_id: "r".into(),
            name: name.into(),
            path: path.into(),
            parent: parent.into(),
            kind: if directory { "directory" } else { "file" }.into(),
            extension: if directory { "" } else { extension(name) }.into(),
            size: (!directory).then_some(3),
            modified: 5,
            hidden,
            created: Some(4),
            accessed: None,
            readonly: false,
        }
    }

    // 표의 모든 경로를 정렬해 돌려준다.
    fn paths(table: &Table) -> Vec<String> {
        let mut paths: Vec<String> = table.records.iter().map(|record| table.path(record)).collect();
        paths.sort();
        paths
    }

    #[test]
    fn entries_survive_the_compact_form() {
        let mut table = Table::new(Root { id: "r".into(), ..Default::default() });
        let source = [entry("문서", true, false), entry("문서/보고서 V2.HWP", false, false), entry(".gitignore", false, true)];
        source.iter().for_each(|item| table.push(item));
        let mut expected = source.to_vec();
        expected[1].extension = "hwp".into();
        assert_eq!(table.records.iter().map(|record| table.entry(record)).collect::<Vec<_>>(), expected);
        assert_eq!(table.find("문서/보고서 V2.HWP").unwrap().lower(), "보고서 v2.hwp");
        assert!(table.find("문서/없음.txt").is_none());
    }

    #[test]
    fn letter_marks_never_reject_a_contained_word() {
        for (name, word) in [("보고서_v2.hwp", "고서_v"), ("abc-123.pdf", "abc-1"), ("ㄳ메모.txt", "ㄳ"), ("가(나)·다", "나)·")] {
            assert_eq!(letters(name) & letters(word), letters(word), "{name} {word}");
        }
        assert_eq!(letters("ㅂㄱㅅ") & letters("보고서"), letters("ㅂㄱㅅ"));
        assert_eq!((letters("ㄳ"), letters("ㅄ")), (letters("ㄱㅅ"), letters("ㅂㅅ")));
        assert_ne!(letters("회의록") & letters("ㅂ"), letters("ㅂ"));
    }

    #[test]
    fn hidden_folders_mark_everything_below_even_when_they_change_later() {
        let mut table = Table::new(Root { id: "r".into(), ..Default::default() });
        for item in [entry("a/b/c.txt", false, false), entry("a", true, true)] {
            table.push(&item);
        }
        table.settle();
        let flags = |table: &Table| table.folders[table.folder_id("a/b").unwrap() as usize].flags & HIDDEN;
        assert_eq!(flags(&table), HIDDEN);
        table.update(std::iter::empty(), &[entry("a", true, false)]);
        assert_eq!(flags(&table), 0);
        table.update(std::iter::empty(), &[entry("a", true, true)]);
        assert_eq!(flags(&table), HIDDEN);
        table.update(["a"].into_iter(), &[]);
        assert_eq!(flags(&table), 0);
    }

    #[test]
    fn diff_and_update_touch_only_the_changed_paths() {
        let mut table = Table::new(Root { id: "r".into(), ..Default::default() });
        for path in ["업무/가.txt", "업무/나.txt", "업무2/가.txt", "업무/하위/다.txt"] {
            table.push(&entry(path, false, false));
        }
        // 업무 폴더만 다시 읽었다: 가는 그대로, 나는 바뀌고, 다는 사라지고, 라가 생겼다.
        let mut fresh = Table::new(table.root.clone());
        let mut changed = entry("업무/나.txt", false, false);
        changed.size = Some(9);
        for item in [entry("업무/가.txt", false, false), changed, entry("업무/새 폴더/라.txt", false, false)] {
            fresh.push(&item);
        }
        let (removed, mut entries) = table.diff(&["업무".into()], &fresh);
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        assert_eq!(removed, vec!["업무/하위/다.txt"]);
        assert_eq!(entries.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(), vec!["업무/나.txt", "업무/새 폴더/라.txt"]);
        table.update(removed.iter().map(String::as_str), &entries);
        assert_eq!(paths(&table), vec!["업무/가.txt", "업무/나.txt", "업무/새 폴더/라.txt", "업무2/가.txt"]);
        assert_eq!(table.find("업무/나.txt").unwrap().size, 9);
        assert_eq!(table.root.count, 4);
        // 파일 하나만 바뀐 경우에는 같은 폴더의 다른 파일을 지우지 않는다.
        let fresh = Table::new(table.root.clone());
        assert_eq!(table.diff(&["업무/가.txt".into()], &fresh).0, vec!["업무/가.txt"]);
    }

    #[test]
    fn folder_links_stay_correct_through_many_changes() {
        // 더하기·바꾸기·지우기를 섞어 되풀이하며, 단순한 목록에 같은 일을 한 결과와 늘 같은지 본다.
        let mut table = Table::new(Root { id: "r".into(), ..Default::default() });
        let mut expected = std::collections::BTreeMap::new();
        let mut seed = 7u64;
        let mut random = |limit: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % limit
        };
        for round in 0..400 {
            let mut path = || format!("{}{}.txt", ["", "가/", "가/나/", "다/"][random(4) as usize], random(12));
            let removed: Vec<String> = (0..round % 5).map(|_| path()).collect();
            let added: Vec<String> = (0..round % 7).map(|_| path()).filter(|path| !removed.contains(path)).collect();
            let entries: Vec<Entry> = added.iter().map(|path| Entry { modified: round, ..entry(path, false, false) }).collect();
            table.update(removed.iter().map(String::as_str), &entries);
            removed.iter().for_each(|path| { expected.remove(path); });
            expected.extend(added.into_iter().map(|path| (path, round)));
            let found: std::collections::BTreeMap<String, u64> = table.records.iter().map(|record| (table.path(record), record.modified)).collect();
            assert_eq!(found, expected, "{round}번째");
            assert_eq!(table.records.len(), expected.len());
            for folder in 0..table.folders.len() as u32 {
                let mut linked: Vec<usize> = table.children(folder).collect();
                linked.sort();
                assert_eq!(linked, (0..table.records.len()).filter(|at| table.records[*at].folder == folder).collect::<Vec<_>>(), "{round}번째 폴더 {folder}");
            }
        }
        assert!(expected.len() > 20);
        // 다시 읽은 결과가 같으면 바뀐 것이 없고, 폴더를 비우면 그 아래만 지운다.
        let all: Vec<Entry> = table.records.iter().map(|record| table.entry(record)).collect();
        let mut fresh = Table::new(table.root.clone());
        all.iter().for_each(|entry| fresh.push(entry));
        assert_eq!(table.diff(&["".into()], &fresh), (vec![], vec![]));
        let mut below = table.diff(&["가".into()], &Table::new(table.root.clone())).0;
        below.sort();
        assert_eq!(below, expected.keys().filter(|path| path.starts_with("가/")).cloned().collect::<Vec<_>>());
    }
}
