// 파일 작업 되돌리기와 다시 실행. 앱을 켜 둔 동안 이 앱에서 한 최근 작업만 기억한다.
use crate::{
    operations::{explain, protect, relocate},
    search::normalize,
    store::Engine,
    trash::{self, Kept},
    visibility::system_file,
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
};
use walkdir::WalkDir;

// 기억하는 작업 수
const LIMIT: usize = 50;
// 되돌리지 못한 작업을 알릴 때 붙이는 말. 화면은 이 말이 있으면 ‘이 작업 건너뛰기’ 단추를 보여 준다.
const SKIPPABLE: &str = " · 이 작업은 건너뛸 수 있습니다.";

// 디스크에 생긴 변화 하나. 반대로 하면 되돌리기, 그것을 다시 반대로 하면 다시 실행이다.
#[derive(Clone, Debug)]
pub enum Change {
    // 옮기거나 이름을 바꿨다: (옮기기 전, 옮긴 뒤). 이름을 맞바꿀 수 있어 한 묶음으로 다룬다.
    Moved(Vec<(PathBuf, PathBuf)>),
    // 새로 만들었다. 되돌리면 휴지통으로 보낸다.
    Created(PathBuf),
    // 빈 폴더를 만들었다. 되돌리면 지우지만, 그 뒤에 넣은 것이 있으면 지우지 않는다.
    Folder(PathBuf),
    // 휴지통으로 보냈다. 되돌리면 제자리에 꺼낸다.
    Trashed(Kept),
    // 비어 있는 폴더를 지웠다. 되돌리면 다시 만든다.
    Removed(PathBuf),
}

// 작업 하나에서 생긴 변화와, 색인을 다시 읽을 경로를 모은다.
#[derive(Default)]
pub struct Log {
    // 화면에 보여 줄 작업 이름
    pub label: String,
    pub changes: Vec<Change>,
    // 새로 만든 폴더마다 그때 들어 있던 항목들. 되돌릴 때 그 뒤에 넣은 것이 있는지 본다.
    pub contents: Contents,
    pub touched: Vec<PathBuf>,
    // 휴지통이 없는 드라이브라 되살릴 수 없게 지워진 항목 수
    pub lost: usize,
}
impl Log {
    // 변화와 그 경로를 함께 적는다. 되살릴 수 없게 지워진 항목은 되돌리기 목록에 넣지 않고 수만 센다.
    pub fn add(&mut self, change: Change) {
        self.touch(&change);
        if let Change::Created(path) = &change {
            if path.is_dir() {
                self.contents.insert(path.clone(), inside(path).map(|(id, _)| id).collect());
            }
        }
        if matches!(&change, Change::Trashed(kept) if kept.lost()) {
            self.lost += 1;
        } else {
            self.changes.push(change);
        }
    }
    // 변화가 생긴 경로를 색인 갱신 대상에 넣는다.
    pub(crate) fn touch(&mut self, change: &Change) {
        match change {
            Change::Moved(pairs) => self.touched.extend(pairs.iter().flat_map(|(from, to)| [from.clone(), to.clone()])),
            Change::Created(path) | Change::Folder(path) | Change::Removed(path) => self.touched.push(path.clone()),
            Change::Trashed(kept) => self.touched.push(kept.original.clone()),
        }
    }
}

// 폴더 → 그 안의 항목들(폴더 안 경로를 줄인 번호). 항목이 아주 많아도 메모리를 적게 쓴다.
type Contents = HashMap<PathBuf, HashSet<u64>>;

// 폴더 안의 항목마다 번호와 폴더 안 경로를 돌려준다. 운영체제가 만드는 파일은 뺀다.
fn inside(folder: &Path) -> impl Iterator<Item = (u64, PathBuf)> + '_ {
    WalkDir::new(folder).min_depth(1).into_iter().flatten().filter(|item| !system_file(&item.file_name().to_string_lossy())).map(move |item| {
        let path = item.path().strip_prefix(folder).unwrap_or(item.path());
        let mut id = DefaultHasher::new();
        normalize(&path.to_string_lossy()).hash(&mut id);
        (id.finish(), path.into())
    })
}

// 되돌릴 수 있는 작업 하나
struct Step {
    // 알림의 단추가 가리키는 번호. 되돌리거나 다시 실행해도 바뀌지 않는다.
    id: u64,
    label: String,
    changes: Vec<Change>,
    contents: Contents,
}

// 되돌리기 목록과 다시 실행 목록
#[derive(Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    // 지금까지 적은 작업 수
    total: u64,
}
impl History {
    // 끝난 작업을 적고 그 번호를 돌려준다. 새 작업을 하면 다시 실행 목록은 비운다.
    pub fn record(&mut self, label: String, changes: Vec<Change>, contents: Contents) -> u64 {
        self.redo.clear();
        self.total += 1;
        self.undo.push(Step { id: self.total, label, changes, contents });
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
        self.total
    }
    // 지금 되돌리거나 다시 실행할 작업 이름
    pub fn labels(&self) -> (Option<&str>, Option<&str>) {
        (self.undo.last().map(|step| step.label.as_str()), self.redo.last().map(|step| step.label.as_str()))
    }
    // 되돌리기(back) 또는 다시 실행 목록
    fn list(&mut self, back: bool) -> &mut Vec<Step> {
        if back { &mut self.undo } else { &mut self.redo }
    }
    // 마지막 작업을 꺼낸다. 알림의 단추처럼 되돌릴 작업(id)이 정해져 있으면 그사이 한 다른 작업은 꺼내지 않는다.
    fn take(&mut self, back: bool, id: Option<u64>) -> Result<Option<Step>, String> {
        let list = self.list(back);
        if id.is_none() || list.last().map(|step| step.id) == id {
            return Ok(list.pop());
        }
        let within = |list: &[Step]| list.iter().any(|step| Some(step.id) == id);
        let reason = if within(list) {
            "그 뒤에 다른 작업을 했습니다. 메인 창의 실행 취소로 차례대로 되돌려 주세요."
        } else if within(self.list(!back)) {
            if back { "이미 되돌린 작업입니다." } else { "이미 다시 실행한 작업입니다." }
        } else {
            "되돌리기 목록에 없는 작업입니다. 건너뛰었거나 그 뒤에 다른 작업을 했을 수 있습니다. 파일은 그대로입니다."
        };
        Err(reason.into())
    }
}

// 화면에 보여 줄 작업 이름. 예: ‘보고서.hwp’ 외 2개 이동
pub fn label(paths: &[PathBuf], action: &str) -> String {
    let name = paths.first().and_then(|path| path.file_name()).map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    match paths.len() {
        0 => action.into(),
        1 => format!("‘{name}’ {action}"),
        count => format!("‘{name}’ 외 {}개 {action}", count - 1),
    }
}

// 반대로 하다 멈춘 까닭과 지금 상태
struct Half {
    error: String,
    // 아직 반대로 하지 못한 변화
    left: Vec<Change>,
    // 이미 반대로 한 만큼. 다시 반대로 할 수 있는 꼴로 적는다.
    done: Vec<Change>,
}

// 변화 하나를 반대로 하고, 다시 반대로 할 수 있는 변화를 돌려준다.
fn revert(engine: &Engine, change: Change) -> Result<Change, Half> {
    let result = match &change {
        Change::Moved(pairs) => {
            let back: Vec<_> = pairs.iter().map(|(from, to)| (to.clone(), from.clone())).collect();
            match relocate(&back) {
                Ok(()) => Ok(Change::Moved(back)),
                // 다른 드라이브로 옮겼던 항목은 Windows의 이동 기능으로 되돌린다. 도중에 멈추면 폴더가 양쪽에 나뉜다.
                #[cfg(windows)]
                Err(stuck) if stuck.far => {
                    use crate::transfer::settle;
                    let (from, to) = &pairs[0];
                    return match crate::windows_file_ops::transfer(&back, true) {
                        Ok(()) => Ok(Change::Moved(back)),
                        Err(error) => Err(Half { error, left: settle(from, to), done: settle(to, from) }),
                    };
                }
                Err(stuck) => {
                    let now: HashMap<_, _> = stuck.moved.into_iter().collect();
                    let (mut left, mut done) = (vec![], vec![]);
                    for (from, to) in pairs {
                        match now.get(to) {
                            Some(place) if place == from => done.push((to.clone(), from.clone())),
                            place => left.push((from.clone(), place.unwrap_or(to).clone())),
                        }
                    }
                    let list = |pairs: Vec<_>| if pairs.is_empty() { vec![] } else { vec![Change::Moved(pairs)] };
                    return Err(Half { error: stuck.error, left: list(left), done: list(done) });
                }
            }
        }
        // 비어 있는 폴더는 휴지통에 쌓지 않고 바로 지운다. 안에 무엇이든 있으면 지워지지 않는다.
        Change::Created(path) | Change::Folder(path) if path.is_dir() && fs::remove_dir(path).is_ok() => Ok(Change::Removed(path.clone())),
        Change::Created(path) | Change::Folder(path) => trash::put(engine, path).map(Change::Trashed),
        Change::Trashed(kept) => trash::restore(kept).map(|()| Change::Created(kept.original.clone())),
        Change::Removed(path) => fs::create_dir_all(path).map(|()| Change::Folder(path.clone())).map_err(|error| explain(error, path, path)),
    };
    result.map_err(|error| Half { error, left: vec![change], done: vec![] })
}

// 변화마다 그 항목이 지금 있는 자리. 한 작업에서 같은 자리를 두 번 거칠 수 있어, 뒤의 변화부터 보며 그 뒤에 옮겨 간 곳까지 따라간다.
fn places(changes: &[Change]) -> Vec<Vec<PathBuf>> {
    let mut moved: HashMap<&Path, PathBuf> = HashMap::new();
    let mut places = vec![];
    for change in changes.iter().rev() {
        let now = |path: &Path| match path.ancestors().find_map(|above| Some((above, moved.get(above)?))) {
            Some((above, place)) if above != path => place.join(path.strip_prefix(above).unwrap()),
            Some((_, place)) => place.clone(),
            None => path.into(),
        };
        places.push(match change {
            Change::Moved(pairs) => pairs.iter().map(|(_, to)| now(to)).collect(),
            Change::Created(path) | Change::Folder(path) => vec![now(path)],
            Change::Trashed(kept) => vec![kept.stored.clone()],
            Change::Removed(_) => vec![],
        });
        let found = places.last().unwrap();
        match change {
            Change::Moved(pairs) => moved.extend(pairs.iter().map(|(from, _)| from.as_path()).zip(found.iter().cloned())),
            Change::Trashed(kept) => drop(moved.insert(&kept.original, kept.stored.clone())),
            _ => {}
        }
    }
    places.reverse();
    places
}

// 지금 되돌릴 수 있는지 살핀다. 되돌릴 수 있는 변화와, 그 뒤에 지워지거나 옮겨져 찾을 수 없는 자리를 돌려준다.
fn check(engine: &Engine, step: &Step) -> Result<(Vec<Change>, Vec<PathBuf>), String> {
    let there = |path: &Path| fs::symlink_metadata(path).is_ok();
    let name = |path: &Path| path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let places = places(&step.changes);
    let known: HashSet<&Path> = places.iter().flatten().map(PathBuf::as_path).collect();
    let (mut left, mut missing, mut created) = (vec![], vec![], vec![]);
    for (change, places) in step.changes.iter().zip(&places) {
        let found: Vec<bool> = places.iter().map(|place| there(place)).collect();
        for (place, _) in places.iter().zip(&found).filter(|(_, found)| !**found) {
            // 들어 있던 폴더까지 보이지 않으면 드라이브가 빠졌거나 네트워크가 끊긴 것일 수 있다. 다시 연결하면 되돌릴 수 있다.
            // 휴지통 폴더는 비우면서 통째로 지울 수 있어 그 위의 폴더를 본다.
            let above = if matches!(change, Change::Trashed(_)) { 2 } else { 1 };
            if let Some(folder) = place.ancestors().skip(above).find(|folder| !known.contains(folder)).filter(|folder| !there(folder)) {
                return Err(format!("폴더를 찾을 수 없습니다: {}. 드라이브나 네트워크가 연결되어 있는지, 폴더 이름이 바뀌지 않았는지 확인해 주세요.", folder.display()));
            }
            missing.push(place.clone());
        }
        if let Change::Moved(pairs) = change {
            let pairs: Vec<_> = pairs.iter().zip(&found).filter(|(_, found)| **found).map(|(pair, _)| pair.clone()).collect();
            if !pairs.is_empty() {
                left.push(Change::Moved(pairs));
            }
        } else if !found.contains(&false) {
            // 만든 폴더에 그 뒤에 넣은 것이 있으면 함께 지우지 않는다.
            if let Change::Folder(folder) = change {
                let mut items = fs::read_dir(folder).into_iter().flatten().flatten().map(|item| item.path());
                if let Some(added) = items.find(|path| !known.contains(path.as_path()) && !system_file(&name(path))) {
                    return Err(format!("폴더를 만든 뒤에 넣은 항목이 있습니다: {}/{}. 이 항목을 옮긴 뒤 다시 시도해 주세요.", name(folder), name(&added)));
                }
            }
            let before = if let Change::Created(path) = change { step.contents.get(path) } else { None };
            if let Some(before) = before {
                let added: Vec<PathBuf> = inside(&places[0]).filter(|(id, _)| !before.contains(id)).map(|(_, path)| path).collect();
                if let Some(first) = added.first() {
                    let more = if added.len() > 1 { format!(" 외 {}개", added.len() - 1) } else { String::new() };
                    return Err(format!("‘{}’ 폴더에 그 뒤에 넣거나 이름을 바꾼 항목이 있습니다: {}{more}. 이 항목을 옮긴 뒤 다시 시도해 주세요.", name(&places[0]), first.display()));
                }
            }
            if let Change::Created(path) | Change::Folder(path) = change {
                created.push(path.clone());
            }
            left.push(change.clone());
        }
    }
    // 만든 폴더를 그 뒤에 연결했다면 지우지 않는다.
    protect(engine, &created).map(|()| (left, missing))
}

// 마지막 작업을 되돌리거나(back) 되돌린 작업을 다시 실행한다. 중간에 실패하면 시작하기 전 상태로 돌린다.
pub fn run(engine: &Engine, back: bool, id: Option<u64>, log: &mut Log) -> Result<Value, String> {
    let step = engine.history.lock().unwrap().take(back, id)?.ok_or(if back { "되돌릴 작업이 없습니다." } else { "다시 실행할 작업이 없습니다." })?;
    let failed = format!("{}: {} 못했습니다.", step.label, if back { "되돌리지" } else { "다시 실행하지" });
    // 그 뒤에 지워지거나 옮겨진 항목은 되돌릴 수 없으므로 빼고, 나머지는 되돌린다. 빠진 자리도 색인을 다시 읽는다.
    let (mut changes, missing) = match check(engine, &step) {
        Ok(checked) => checked,
        Err(error) => {
            engine.history.lock().unwrap().list(back).push(step);
            return Err(format!("{failed} {error}{SKIPPABLE}"));
        }
    };
    let Step { id, label, contents, .. } = step;
    log.touched.extend(missing.iter().cloned());
    if changes.is_empty() {
        return Err(format!("{failed} 그 뒤에 파일이 옮겨지거나 지워져 되돌리기 목록에서 뺐습니다."));
    }
    let mut done = vec![];
    while let Some(change) = changes.pop() {
        match revert(engine, change) {
            Ok(inverse) => {
                log.touch(&inverse);
                done.push(inverse);
            }
            Err(half) => {
                let error = half.error;
                half.left.iter().chain(&half.done).for_each(|change| log.touch(change));
                changes.extend(half.left);
                done.extend(half.done);
                // 이미 되돌린 변화를 다시 반대로 해 시작하기 전 상태로 돌린다. 그것도 안 되는 변화는 되돌린 채로 둔다.
                while let Some(change) = done.pop() {
                    let again = revert(engine, change).map_or_else(|half| half.done, |original| vec![original]);
                    again.iter().for_each(|change| log.touch(change));
                    changes.extend(again);
                }
                engine.history.lock().unwrap().list(back).push(Step { id, label, changes, contents });
                return Err(format!("{failed} {error}{SKIPPABLE}"));
            }
        }
    }
    // 되돌리느라 지운 새 파일이 휴지통 없는 드라이브에서 완전히 지워졌으면 그 항목은 다시 실행할 수 없다.
    done.retain(|change| !matches!(change, Change::Trashed(kept) if kept.lost()));
    if !done.is_empty() {
        engine.history.lock().unwrap().list(!back).push(Step { id, label: label.clone(), changes: done, contents });
    }
    Ok(json!({"count": 1, "label": label, "undoId": id, "missing": missing.len()}))
}

// 원래 자리에 다른 파일이 생기는 등으로 막힌 작업을 목록에서 빼, 그 앞의 작업을 되돌릴 수 있게 한다. 파일은 바꾸지 않는다.
pub fn skip(engine: &Engine, back: bool, id: Option<u64>) -> Result<Value, String> {
    let mut history = engine.history.lock().unwrap();
    let step = history.take(back, id)?.ok_or("건너뛸 작업이 없습니다.")?;
    let next = history.list(back).last();
    Ok(json!({"count": 1, "label": step.label, "next": next.map(|step| step.label.as_str()), "undoId": next.map(|step| step.id)}))
}
