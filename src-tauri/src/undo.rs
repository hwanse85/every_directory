// 파일 작업 되돌리기와 다시 실행. 앱을 켜 둔 동안 이 앱에서 한 최근 작업만 기억한다.
use crate::{
    operations::{protect, relocate},
    store::Engine,
    trash::{self, Kept},
};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

// 기억하는 작업 수
const LIMIT: usize = 50;

// 디스크에 생긴 변화 하나. 반대로 하면 되돌리기, 그것을 다시 반대로 하면 다시 실행이다.
#[derive(Clone, Debug)]
pub enum Change {
    // 옮기거나 이름을 바꿨다: (옮기기 전, 옮긴 뒤). 이름을 맞바꿀 수 있어 한 묶음으로 다룬다.
    Moved(Vec<(PathBuf, PathBuf)>),
    // 새로 만들었다. 되돌리면 휴지통으로 보낸다.
    Created(PathBuf),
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
}
impl Log {
    // 변화와 그 경로를 함께 적는다.
    pub fn add(&mut self, change: Change) {
        self.touch(&change);
        self.changes.push(change);
    }
    // 변화가 생긴 경로를 색인 갱신 대상에 넣는다.
    fn touch(&mut self, change: &Change) {
        match change {
            Change::Moved(pairs) => self.touched.extend(pairs.iter().flat_map(|(from, to)| [from.clone(), to.clone()])),
            Change::Created(path) | Change::Removed(path) => self.touched.push(path.clone()),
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

// 변화 하나를 반대로 하고, 다시 반대로 할 수 있는 변화를 돌려준다.
fn revert(engine: &Engine, change: &Change) -> Result<Change, String> {
    match change {
        Change::Moved(pairs) => {
            let back: Vec<_> = pairs.iter().map(|(from, to)| (to.clone(), from.clone())).collect();
            relocate(&back)?;
            Ok(Change::Moved(back))
        }
        // 비어 있는 폴더는 휴지통에 쌓지 않고 바로 지운다. 안에 무엇이든 있으면 지워지지 않는다.
        Change::Created(path) if path.is_dir() && fs::remove_dir(path).is_ok() => Ok(Change::Removed(path.clone())),
        Change::Created(path) => Ok(Change::Trashed(trash::put(engine, path)?)),
        Change::Trashed(kept) => {
            trash::restore(kept)?;
            Ok(Change::Created(kept.original.clone()))
        }
        Change::Removed(path) => {
            fs::create_dir_all(path).map_err(|e| e.to_string())?;
            Ok(Change::Created(path.clone()))
        }
    }
}

// 되돌릴 파일이 이미 없어져 다시 시도해도 소용없는지 확인한다.
fn gone(change: &Change) -> bool {
    let missing = |path: &Path| fs::symlink_metadata(path).is_err();
    match change {
        Change::Moved(pairs) => pairs.iter().any(|(_, now)| missing(now)),
        Change::Created(path) => missing(path),
        Change::Trashed(kept) => missing(&kept.stored),
        Change::Removed(_) => false,
    }
}

// 마지막 작업을 되돌리거나(back) 되돌린 작업을 다시 실행한다. 중간에 실패하면 시작하기 전 상태로 돌린다.
pub fn run(engine: &Engine, back: bool, log: &mut Log) -> Result<Value, String> {
    let step = engine.history.lock().unwrap().list(back).pop();
    let Step { label, mut changes } = step.ok_or(if back { "되돌릴 작업이 없습니다." } else { "다시 실행할 작업이 없습니다." })?;
    // 만든 폴더를 그 뒤에 연결했다면 지우지 않는다.
    let created: Vec<PathBuf> = changes.iter().filter_map(|change| if let Change::Created(path) = change { Some(path.clone()) } else { None }).collect();
    if let Err(error) = protect(engine, &created) {
        engine.history.lock().unwrap().list(back).push(Step { label, changes });
        return Err(error);
    }
    let mut done = vec![];
    while let Some(change) = changes.pop() {
        match revert(engine, &change) {
            Ok(inverse) => {
                log.touch(&inverse);
                done.push(inverse);
            }
            Err(error) => {
                changes.push(change);
                while let Some(change) = done.pop() {
                    if let Ok(original) = revert(engine, &change) {
                        log.touch(&original);
                        changes.push(original);
                    }
                }
                let action = if back { "되돌리지" } else { "다시 실행하지" };
                if changes.iter().any(gone) {
                    return Err(format!("{label}: {action} 못했습니다. 그 뒤에 파일이 옮겨지거나 지워져 되돌리기 목록에서 뺐습니다. ({error})"));
                }
                engine.history.lock().unwrap().list(back).push(Step { label: label.clone(), changes });
                return Err(format!("{label}: {action} 못했습니다. {error}"));
            }
        }
    }
    engine.history.lock().unwrap().list(!back).push(Step { label: label.clone(), changes: done });
    Ok(json!({"count": 1, "label": label}))
}
