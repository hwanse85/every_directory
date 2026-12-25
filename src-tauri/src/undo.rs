// 파일 작업 되돌리기와 다시 실행. 앱을 켜 둔 동안 이 앱에서 한 최근 작업만 기억한다.
use crate::{
    operations::{explain, protect, relocate},
    store::Engine,
    trash::{self, Kept},
    visibility::system_file,
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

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
    pub touched: Vec<PathBuf>,
    // 휴지통이 없는 드라이브라 되살릴 수 없게 지워진 항목 수
    pub lost: usize,
}
impl Log {
    // 변화와 그 경로를 함께 적는다. 되살릴 수 없게 지워진 항목은 되돌리기 목록에 넣지 않고 수만 센다.
    pub fn add(&mut self, change: Change) {
        self.touch(&change);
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

// 되돌릴 수 있는 작업 하나
struct Step {
    label: String,
    changes: Vec<Change>,
}

// 되돌리기 목록과 다시 실행 목록
#[derive(Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
}
impl History {
    // 끝난 작업을 적는다. 새 작업을 하면 다시 실행 목록은 비운다.
    pub fn record(&mut self, label: String, changes: Vec<Change>) {
        self.redo.clear();
        self.undo.push(Step { label, changes });
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
    }
    // 지금 되돌리거나 다시 실행할 작업 이름
    pub fn labels(&self) -> (Option<&str>, Option<&str>) {
        (self.undo.last().map(|step| step.label.as_str()), self.redo.last().map(|step| step.label.as_str()))
    }
    // 되돌리기(back) 또는 다시 실행 목록
    fn list(&mut self, back: bool) -> &mut Vec<Step> {
        if back { &mut self.undo } else { &mut self.redo }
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

// 변화가 남긴 항목이 지금 있는 자리
fn places(change: &Change) -> Vec<&Path> {
    match change {
        Change::Moved(pairs) => pairs.iter().map(|(_, now)| now.as_path()).collect(),
        Change::Created(path) | Change::Folder(path) => vec![path],
        Change::Trashed(kept) => vec![&kept.stored],
        Change::Removed(_) => vec![],
    }
}

// 지금 되돌릴 수 있는지 살핀다. 그 뒤에 지워지거나 옮겨져 찾을 수 없는 자리를 돌려준다.
fn check(engine: &Engine, changes: &[Change]) -> Result<HashSet<PathBuf>, String> {
    let there = |path: &Path| fs::symlink_metadata(path).is_ok();
    let known: HashSet<&Path> = changes.iter().flat_map(places).collect();
    let missing: HashSet<PathBuf> = known.iter().filter(|path| !there(path)).map(|path| path.to_path_buf()).collect();
    // 들어 있던 폴더까지 보이지 않으면 드라이브가 빠졌거나 네트워크가 끊긴 것일 수 있다. 다시 연결하면 되돌릴 수 있다.
    if let Some(folder) = missing.iter().filter_map(|path| path.parent()).find(|folder| !there(folder)) {
        return Err(format!("폴더를 찾을 수 없습니다: {}. 드라이브나 네트워크가 연결되어 있는지, 폴더 이름이 바뀌지 않았는지 확인해 주세요.", folder.display()));
    }
    // 만든 폴더에 그 뒤에 넣은 것이 있으면 함께 지우지 않는다.
    for folder in changes.iter().filter_map(|change| if let Change::Folder(path) = change { Some(path) } else { None }) {
        let mut items = fs::read_dir(folder).into_iter().flatten().flatten().map(|item| item.path());
        if let Some(added) = items.find(|path| !known.contains(path.as_path()) && !path.file_name().is_some_and(|name| system_file(&name.to_string_lossy()))) {
            let name = |path: &Path| path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            return Err(format!("폴더를 만든 뒤에 넣은 항목이 있습니다: {}/{}. 이 항목을 옮긴 뒤 다시 시도해 주세요.", name(folder), name(&added)));
        }
    }
    // 만든 폴더를 그 뒤에 연결했다면 지우지 않는다.
    let created: Vec<PathBuf> = changes.iter().filter_map(|change| if let Change::Created(path) | Change::Folder(path) = change { Some(path.clone()) } else { None }).collect();
    protect(engine, &created).map(|()| missing)
}

// 찾을 수 없는 항목을 뺀 변화. 남는 것이 없으면 None이다.
fn remaining(change: Change, missing: &HashSet<PathBuf>) -> Option<Change> {
    if let Change::Moved(pairs) = change {
        let pairs: Vec<_> = pairs.into_iter().filter(|(_, now)| !missing.contains(now)).collect();
        return (!pairs.is_empty()).then_some(Change::Moved(pairs));
    }
    let gone = places(&change).iter().any(|path| missing.contains(*path));
    (!gone).then_some(change)
}

// 마지막 작업을 되돌리거나(back) 되돌린 작업을 다시 실행한다. 중간에 실패하면 시작하기 전 상태로 돌린다.
// 알림의 단추처럼 되돌릴 작업이 정해져 있으면 name으로 그 이름을 받아, 그사이 한 다른 작업은 되돌리지 않는다.
pub fn run(engine: &Engine, back: bool, name: Option<&str>, log: &mut Log) -> Result<Value, String> {
    let step = {
        let mut history = engine.history.lock().unwrap();
        let last = history.list(back).last().map(|step| step.label.as_str());
        if name.is_some() && last.is_some() && name != last {
            return Err("그 뒤에 다른 작업을 했습니다. 메인 창에서 차례대로 되돌려 주세요.".into());
        }
        history.list(back).pop()
    };
    let Step { label, changes } = step.ok_or(if back { "되돌릴 작업이 없습니다." } else { "다시 실행할 작업이 없습니다." })?;
    let failed = format!("{label}: {} 못했습니다.", if back { "되돌리지" } else { "다시 실행하지" });
    let missing = match check(engine, &changes) {
        Ok(missing) => missing,
        Err(error) => {
            engine.history.lock().unwrap().list(back).push(Step { label, changes });
            return Err(format!("{failed} {error}{SKIPPABLE}"));
        }
    };
    // 그 뒤에 지워지거나 옮겨진 항목은 되돌릴 수 없으므로 빼고, 나머지는 되돌린다. 빠진 자리도 색인을 다시 읽는다.
    log.touched.extend(missing.iter().cloned());
    let mut changes: Vec<Change> = changes.into_iter().filter_map(|change| remaining(change, &missing)).collect();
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
                engine.history.lock().unwrap().list(back).push(Step { label, changes });
                return Err(format!("{failed} {error}{SKIPPABLE}"));
            }
        }
    }
    // 되돌리느라 지운 새 파일이 휴지통 없는 드라이브에서 완전히 지워졌으면 그 항목은 다시 실행할 수 없다.
    done.retain(|change| !matches!(change, Change::Trashed(kept) if kept.lost()));
    if !done.is_empty() {
        engine.history.lock().unwrap().list(!back).push(Step { label: label.clone(), changes: done });
    }
    Ok(json!({"count": 1, "label": label, "missing": missing.len()}))
}

// 원래 자리에 다른 파일이 생기는 등으로 막힌 작업을 목록에서 빼, 그 앞의 작업을 되돌릴 수 있게 한다. 파일은 바꾸지 않는다.
pub fn skip(engine: &Engine, back: bool) -> Result<Value, String> {
    let mut history = engine.history.lock().unwrap();
    let step = history.list(back).pop().ok_or("건너뛸 작업이 없습니다.")?;
    let next = history.list(back).last().map(|step| step.label.clone());
    Ok(json!({"count": 1, "label": step.label, "next": next}))
}
