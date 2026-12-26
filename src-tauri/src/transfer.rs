// 복사와 이동. 이름이 겹치면 먼저 알려 주고, 고른 방법대로 바꾸거나 둘 다 두거나 건너뛴다.
use crate::{
    operations::{copy_target, explain, keep_name, link_error, move_unused, rename_new, tag_owner, unused},
    search::normalize,
    store::{millis, Engine},
    trash,
    undo::{Change, Log},
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

// 이름이 겹칠 때의 처리 방법
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Choice {
    // 아무것도 바꾸지 않고 겹치는 항목을 알려 준다.
    Ask,
    // 있던 파일을 휴지통으로 보내고 새 파일을 둔다. 폴더끼리는 합친다.
    Replace,
    // 새 항목에 번호를 붙여 둘 다 둔다.
    Both,
    Skip,
}

// 겹치는 항목마다 고른 방법(원본 경로 → 방법). 없는 항목은 all을 따른다.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct Conflict {
    pub all: Option<Choice>,
    pub each: HashMap<String, Choice>,
}

// 옮길 항목 하나. replace면 대상 자리의 파일을 휴지통으로 보낸 뒤 옮긴다.
struct Plan {
    source: PathBuf,
    target: PathBuf,
    replace: bool,
}

// 겹치는 두 항목을 사용자가 비교할 수 있게 크기와 수정 시각을 담는다.
fn describe(source: &Path, target: &Path) -> Value {
    let info = |path: &Path| fs::metadata(path).map_or(Value::Null, |metadata| json!({"directory": metadata.is_dir(), "size": metadata.len(), "modified": millis(metadata.modified())}));
    json!({"key": source, "name": target.file_name().map(|name| name.to_string_lossy()), "source": info(source), "target": info(target)})
}

// 같은 이름의 폴더를 합친다. 안쪽 항목을 하나씩 계획에 넣고 같은 이름의 파일은 바꾼다.
fn merge(source: &Path, target: &Path, plans: &mut Vec<Plan>) -> Result<(), String> {
    let mut reserved = HashSet::new();
    for item in fs::read_dir(source).map_err(|e| e.to_string())? {
        let from = item.map_err(|e| e.to_string())?.path();
        if tag_owner(&from, target).is_some() {
            continue;
        }
        let kind = fs::symlink_metadata(&from).map_err(|e| e.to_string())?.file_type();
        if kind.is_symlink() {
            return Err(link_error(&from, "합칠"));
        }
        let to = target.join(from.file_name().ok_or("파일명이 없습니다.")?);
        match fs::symlink_metadata(&to) {
            Err(_) => plans.push(Plan { source: from, target: to, replace: false }),
            Ok(there) if there.is_dir() && kind.is_dir() => merge(&from, &to, plans)?,
            Ok(there) if there.is_file() && kind.is_file() => plans.push(Plan { source: from, target: to, replace: true }),
            // 파일과 폴더의 이름이 같으면 어느 쪽도 없애지 않고 둘 다 둔다.
            Ok(_) => plans.push(Plan { target: copy_target(&from, target, &mut reserved)?, source: from, replace: false }),
        }
    }
    Ok(())
}

// 모두 옮겨 비어 있게 된 원본 폴더를 안쪽부터 지운다. 남은 것이 있는 폴더는 지워지지 않는다.
fn sweep(folder: &Path, log: &mut Log) {
    for item in fs::read_dir(folder).into_iter().flatten().flatten() {
        if item.file_type().is_ok_and(|kind| kind.is_dir()) {
            sweep(&item.path(), log);
        }
    }
    if fs::remove_dir(folder).is_ok() {
        log.add(Change::Removed(folder.into()));
    }
}

// 임시 폴더에 준비한 새 항목(ready)을 대상 자리에 놓고 적는다. 있던 파일은 그 직전에 휴지통으로 보내고, 놓지 못하면 제자리로 돌린다.
fn place(engine: &Engine, ready: &Path, plan: &Plan, done: Change, log: &mut Log) -> Result<(), String> {
    let kept = if plan.replace { Some(trash::put(engine, &plan.target)?) } else { None };
    put_down(ready, &plan.target, kept, done, log)
}

// 비운 자리에 새 항목을 놓고 적는다. 놓지 못하면 휴지통으로 보낸 파일(kept)을 제자리로 돌린다.
fn put_down(ready: &Path, target: &Path, kept: Option<trash::Kept>, done: Change, log: &mut Log) -> Result<(), String> {
    if let Err(error) = move_unused(ready, target) {
        if let Some(kept) = kept {
            if let Err(failed) = trash::restore(&kept) {
                let place = if kept.lost() { "바꾸려던 파일은 이 앱에서 되살릴 수 없습니다. 운영체제 휴지통을 확인해 주세요.".into() } else { format!("바꾸려던 파일은 휴지통에 있습니다: {failed}") };
                log.add(Change::Trashed(kept));
                return Err(format!("{error} {place}"));
            }
        }
        return Err(error);
    }
    // 휴지통이 없는 드라이브에서 지워진 파일은 되살릴 수 없으므로, 그 자리에 놓은 일도 되돌리기 목록에 넣지 않는다.
    let lost = kept.as_ref().is_some_and(trash::Kept::lost);
    if let Some(kept) = kept {
        log.add(Change::Trashed(kept));
    }
    if lost { log.touch(&done) } else { log.add(done) }
    Ok(())
}

// 저장 창에서 고른 자리에 파일을 만든다. write가 임시 폴더에 다 쓰면 제자리에 놓고, 창에서 ‘바꾸기’를 고른 기존 파일은 휴지통에 보관한다.
pub(crate) fn save(engine: &Engine, target: &Path, write: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    let (Some(folder), Some(name), true) = (target.parent(), target.file_name(), target.is_absolute()) else {
        return Err("저장 경로가 올바르지 않습니다.".into());
    };
    // 연결 폴더 안인지 알 수 있게 링크를 푼 실제 경로를 쓴다.
    let folder = crate::volumes::real_path(folder).map_err(|error| explain(error, folder, folder))?;
    let target = folder.join(name);
    let there = fs::symlink_metadata(&target).ok();
    if there.as_ref().is_some_and(|there| !there.is_file()) || target.starts_with(&engine.data) {
        return Err(format!("이 자리에는 저장할 수 없습니다: {}. 다른 폴더나 이름을 골라 주세요.", target.display()));
    }
    let staging = staging(&folder)?;
    let ready = staging.path().join("result");
    write(&ready)?;
    let kept = match there {
        None => None,
        Some(there) => match trash::put(engine, &target) {
            Ok(kept) => Some(kept),
            // Windows는 휴지통이 없는 드라이브면 완전히 지울지 직접 묻는다. 거절한 파일은 그대로 둔다.
            Err(error) if cfg!(windows) => return Err(error),
            // 맥에서 연 공유 폴더처럼 휴지통이 없는 곳에서는, 저장 창에서 ‘바꾸기’를 확인받은 파일을 새 파일로 한 번에 바꾼다.
            Err(_) => {
                let now = fs::symlink_metadata(&target).map_err(|error| explain(error, &target, &target))?;
                if (now.len(), now.modified().ok()) != (there.len(), there.modified().ok()) {
                    return Err(format!("저장하는 동안 다른 프로그램이 이 파일을 바꿨습니다: {}. 내용을 확인한 뒤 다시 저장해 주세요.", name.to_string_lossy()));
                }
                return fs::rename(&ready, &target).map_err(|error| explain(error, &target, &target));
            }
        },
    };
    put_down(&ready, &target, kept, Change::Created(target.clone()), &mut Log::default())
}

// 작업하는 동안 새 항목을 담아 두는 숨은 폴더를 대상 폴더 안에 만든다. 돌려준 값이 사라질 때 안의 항목과 함께 지워진다.
pub(crate) fn staging(destination: &Path) -> Result<tempfile::TempDir, String> {
    tempfile::Builder::new().prefix(".ed-work-").tempdir_in(destination).map_err(|error| explain(error, destination, destination))
}

// 원본을 모두 임시 폴더에 복사한 뒤 한꺼번에 제자리로 옮긴다. 복사하다 실패하면 아무것도 바뀌지 않는다.
fn copy(engine: &Engine, plans: &[Plan], destination: &Path, log: &mut Log) -> Result<(), String> {
    if plans.is_empty() {
        return Ok(());
    }
    let staging = staging(destination)?;
    let mut names = HashSet::new();
    let copies: Vec<(PathBuf, PathBuf)> = plans
        .iter()
        .enumerate()
        .map(|(number, plan)| {
            let name = plan.target.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let name = if names.insert(normalize(&name)) { name } else { format!("{number}-{name}") };
            (plan.source.clone(), staging.path().join(name))
        })
        .collect();
    // Windows에서는 전체를 한 번에 넘겨 진행률과 취소 버튼이 있는 창 하나로 보여 준다.
    #[cfg(windows)]
    crate::windows_file_ops::transfer(&copies, false)?;
    #[cfg(not(windows))]
    for (source, output) in &copies {
        crate::operations::copy_node(source, output)?;
    }
    for (plan, (_, output)) in plans.iter().zip(&copies) {
        place(engine, output, plan, Change::Created(plan.target.clone()), log)?;
    }
    Ok(())
}

// 다른 드라이브로 옮기다 멈춘 항목이 지금 어디에 있는지 살펴 실제로 바뀐 만큼을 돌려준다.
// 폴더가 양쪽에 나뉘었으면 안쪽 항목까지 하나씩 본다.
#[cfg(any(windows, test))]
pub(crate) fn settle(source: &Path, target: &Path) -> Vec<Change> {
    let there = |path: &Path| fs::symlink_metadata(path).ok();
    match (there(source), there(target)) {
        (None, Some(_)) => vec![Change::Moved(vec![(source.into(), target.into())])],
        (Some(_), Some(arrived)) => {
            let mut changes = vec![if arrived.is_dir() { Change::Folder(target.into()) } else { Change::Created(target.into()) }];
            if arrived.is_dir() {
                for item in fs::read_dir(target).into_iter().flatten().flatten() {
                    changes.extend(settle(&source.join(item.file_name()), &item.path()));
                }
            }
            changes
        }
        _ => vec![],
    }
}

// 다른 드라이브로 옮긴다. send는 진행 창이 있는 Windows의 이동 기능이다.
// 도중에 취소하거나 잠긴 파일에서 멈춰도 실제로 옮겨진 만큼을 적어, 남은 파일을 잃지 않고 되돌릴 수 있게 한다.
#[cfg(any(windows, test))]
fn carry(engine: &Engine, far: Vec<Plan>, staging: Option<&Path>, log: &mut Log, send: impl Fn(&[(PathBuf, PathBuf)]) -> Result<(), String>) -> Result<(), String> {
    let (replacing, fresh): (Vec<Plan>, Vec<Plan>) = far.into_iter().partition(|plan| plan.replace);
    let pairs: Vec<_> = fresh.into_iter().map(|plan| (plan.source, plan.target)).collect();
    for (_, target) in &pairs {
        unused(target)?;
    }
    if !pairs.is_empty() {
        let result = send(&pairs);
        pairs.iter().flat_map(|(source, target)| settle(source, target)).for_each(|change| log.add(change));
        result?;
    }
    // 있던 파일을 바꾸는 항목은 새 파일이 대상 드라이브에 다 온 뒤에 하나씩 바꾼다.
    for plan in &replacing {
        let ready = waiting(staging, plan);
        let sent = send(&[(plan.source.clone(), ready.clone())]);
        let arrived = sent.is_ok();
        let result = sent.and_then(|()| place(engine, &ready, plan, Change::Moved(vec![(plan.source.clone(), plan.target.clone())]), log));
        if let Err(error) = result {
            return Err(give_back(&ready, plan, arrived, log, error, &send));
        }
    }
    Ok(())
}

// 옮기는 항목을 잠시 두는 자리. 바꿀 파일이 없으면 바로 대상 자리다. 도중에 멈춰도 무슨 파일인지 알 수 있게 이름을 그대로 쓴다.
fn waiting(staging: Option<&Path>, plan: &Plan) -> PathBuf {
    match (staging, plan.target.file_name()) {
        (Some(folder), Some(name)) if plan.replace => folder.join(name),
        _ => plan.target.clone(),
    }
}

// 제자리에 놓지 못한 새 파일을 원래 자리로 돌린다. 그것도 안 되면 대상 폴더에 번호를 붙여 남긴다.
// arrived는 새 파일이 임시 폴더로 다 옮겨 왔는지다. 다 왔으면 그것이 하나뿐인 원본이므로, 그 사이 원래 자리에 다른 파일이 생겼어도 지우지 않는다.
fn give_back(ready: &Path, plan: &Plan, arrived: bool, log: &mut Log, error: String, send: &impl Fn(&[(PathBuf, PathBuf)]) -> Result<(), String>) -> String {
    let taken = fs::symlink_metadata(&plan.source).is_ok();
    if !arrived && taken {
        // 옮기다 멈춰 원본이 제자리에 있다. 임시 폴더에 온 것은 복사하다 만 파일이다.
        let _ = fs::remove_file(ready);
        return error;
    }
    if fs::symlink_metadata(ready).is_err() || !taken && (rename_new(ready, &plan.source).is_ok() || send(&[(ready.into(), plan.source.clone())]).is_ok()) {
        return error;
    }
    let folder = plan.target.parent().unwrap_or(&plan.target);
    match copy_target(&plan.target, folder, &mut HashSet::new()).and_then(|spare| move_unused(ready, &spare).map(|()| spare)) {
        Ok(spare) => {
            let name = spare.file_name().unwrap_or_default().to_string_lossy().into_owned();
            log.add(Change::Moved(vec![(plan.source.clone(), spare)]));
            format!("{error} 옮기던 파일은 ‘{name}’(으)로 두었습니다.")
        }
        Err(_) => format!("{error} 옮기던 파일은 숨은 폴더에 남아 있습니다: {}", ready.display()),
    }
}

// 고른 항목을 옮긴다. 있던 파일을 바꿀 때는 새 파일을 먼저 대상 폴더 안의 임시 폴더로 가져와, 옮길 수 없는 파일 때문에 있던 파일만 없어지는 일을 막는다.
fn shift(engine: &Engine, plans: Vec<Plan>, destination: &Path, log: &mut Log) -> Result<(), String> {
    let staging = if plans.iter().any(|plan| plan.replace) { Some(staging(destination)?.keep()) } else { None };
    let result = shift_all(engine, plans, destination, staging.as_deref(), log);
    // 빈 폴더만 지운다. 제자리로 돌리지 못한 파일이 남아 있으면 그대로 둔다.
    if let Some(folder) = staging {
        let _ = fs::remove_dir(folder);
    }
    result
}

// 같은 드라이브에서는 바로 옮기고, 다른 드라이브로 가는 항목은 복사가 끝난 뒤에만 원본을 정리한다.
fn shift_all(engine: &Engine, plans: Vec<Plan>, destination: &Path, staging: Option<&Path>, log: &mut Log) -> Result<(), String> {
    let mut far = vec![];
    for plan in plans {
        let ready = waiting(staging, &plan);
        match rename_new(&plan.source, &ready) {
            Err(error) if error.kind() == std::io::ErrorKind::CrossesDevices => {
                far.push(plan);
                continue;
            }
            result => result.map_err(|error| explain(error, &plan.source, &plan.target))?,
        }
        let done = Change::Moved(vec![(plan.source.clone(), plan.target.clone())]);
        if !plan.replace {
            log.add(done);
        } else if let Err(error) = place(engine, &ready, &plan, done, log) {
            return Err(give_back(&ready, &plan, true, log, error, &|_| Err(String::new())));
        }
    }
    #[cfg(windows)]
    {
        let _ = destination;
        carry(engine, far, staging, log, |pairs| crate::windows_file_ops::transfer(pairs, true))
    }
    #[cfg(not(windows))]
    {
        copy(engine, &far, destination, log)?;
        for plan in &far {
            log.add(Change::Trashed(trash::put(engine, &plan.source)?));
        }
        Ok(())
    }
}

// 고른 항목을 대상 폴더로 복사하거나 옮긴다. 이름이 겹치고 방법을 정하지 않았으면 겹치는 목록만 돌려준다.
pub fn run(engine: &Engine, sources: &[PathBuf], destination: &Path, moving: bool, conflict: &Conflict, log: &mut Log) -> Result<Value, String> {
    let mut plans = vec![];
    let mut conflicts = vec![];
    let mut merged = vec![];
    let mut reserved = HashSet::new();
    let mut skipped = 0;
    for source in sources {
        if source.is_dir() && destination.starts_with(source) {
            return Err("원본 폴더 내부로 복사하거나 이동할 수 없습니다.".into());
        }
        if tag_owner(source, destination).is_some_and(|owner| sources.contains(&owner)) {
            continue;
        }
        let name = source.file_name().ok_or("드라이브 전체는 복사하거나 옮길 수 없습니다.")?.to_string_lossy();
        keep_name(&name)?;
        let target = destination.join(&*name);
        let here = source.parent() == Some(destination);
        if moving && here {
            continue;
        }
        let taken = reserved.contains(&normalize(&name));
        if !taken && unused(&target).is_ok() {
            reserved.insert(normalize(&name));
            plans.push(Plan { source: source.clone(), target, replace: false });
            continue;
        }
        // 같은 폴더에 복사하거나 고른 항목끼리 이름이 같으면 묻지 않고 번호를 붙인다.
        let choice = if here || taken { Choice::Both } else { conflict.each.get(&*source.to_string_lossy()).copied().or(conflict.all).unwrap_or(if moving { Choice::Ask } else { Choice::Both }) };
        let same_kind = source.is_dir() == target.is_dir();
        match choice {
            Choice::Skip => skipped += 1,
            Choice::Ask if conflict.all != Some(Choice::Ask) => return Err(format!("이미 존재하는 이름입니다: {}", target.display())),
            Choice::Ask => conflicts.push(describe(source, &target)),
            Choice::Replace if same_kind => {
                reserved.insert(normalize(&name));
                if source.is_dir() {
                    merge(source, &target, &mut plans)?;
                    merged.push(source.clone());
                } else {
                    plans.push(Plan { source: source.clone(), target, replace: true });
                }
            }
            // 파일과 폴더의 이름이 같으면 바꾸지 않고 둘 다 둔다.
            Choice::Replace | Choice::Both => plans.push(Plan { source: source.clone(), target: copy_target(source, destination, &mut reserved)?, replace: false }),
        }
    }
    if !conflicts.is_empty() {
        return Ok(json!({"count": 0, "conflicts": conflicts}));
    }
    // 겹쳐서 번호를 붙인 항목 수. 한 항목이면 새 이름도 알려 준다.
    let numbered = plans.iter().filter(|plan| plan.target.file_name() != plan.source.file_name()).count();
    let names: Vec<String> = match &plans[..] {
        [only] if merged.is_empty() => vec![only.target.file_name().unwrap_or_default().to_string_lossy().into_owned()],
        _ => vec![],
    };
    if moving {
        shift(engine, plans, destination, log)?;
        for folder in merged {
            sweep(&folder, log);
        }
    } else {
        copy(engine, &plans, destination, log)?;
    }
    Ok(json!({"count": sources.len() - skipped, "skipped": skipped, "names": names, "numbered": numbered}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{dispatch, operations::perform};
    use std::{collections::BTreeMap, sync::Arc};

    // 서로 다른 드라이브 역할을 하는 폴더 ‘가’와 ‘나’가 든 연결 폴더
    struct Desk {
        _temp: tempfile::TempDir,
        engine: Arc<Engine>,
        root: PathBuf,
    }
    impl Desk {
        fn new(files: &[(&str, &str)]) -> Self {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().canonicalize().unwrap().join("업무");
            for (path, content) in files {
                let path = root.join(path);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, content).unwrap();
            }
            let engine = Engine::new(temp.path().join("data")).unwrap();
            engine.scan(&json!({"absolutePath":root})).unwrap();
            Self { _temp: temp, engine, root }
        }
        // 휴지통을 뺀 파일과 내용. 작업 중에 쓰는 숨은 폴더가 남아 있으면 함께 보인다.
        fn look(&self) -> BTreeMap<String, String> {
            let text = |path: &Path| if path.is_dir() { "/".into() } else { fs::read_to_string(path).unwrap() };
            let items = walkdir::WalkDir::new(&self.root).min_depth(1).into_iter().filter_entry(|entry| entry.file_name() != trash::FOLDER);
            items.map(|entry| entry.unwrap().into_path()).map(|path| (path.strip_prefix(&self.root).unwrap().to_string_lossy().replace('\\', "/"), text(&path))).collect()
        }
        // (원본, 대상, 바꾸기)를 다른 드라이브로 옮기듯 send로 옮긴다.
        fn carry(&self, items: &[(&str, &str, bool)], send: impl Fn(&[(PathBuf, PathBuf)]) -> Result<(), String>) -> Result<Value, String> {
            let far = items.iter().map(|(source, target, replace)| Plan { source: self.root.join(source), target: self.root.join(target), replace: *replace }).collect();
            perform(&self.engine, |log| {
                let folder = staging(&self.root.join("나"))?.keep();
                let result = carry(&self.engine, far, Some(&folder), log, send);
                let _ = fs::remove_dir(folder);
                result.map(|()| json!({"count": 1}))
            })
        }
        fn step(&self, action: &str) {
            dispatch(&self.engine, "operation", json!({"action":action,"entries":[]})).unwrap();
        }
    }
    // 다른 드라이브로 옮기기를 흉내 낸다. stop으로 끝나는 파일은 복사하다 만 채로 멈춘다.
    fn send(pairs: &[(PathBuf, PathBuf)], stop: &str) -> Result<(), String> {
        for (from, to) in pairs {
            if from.is_dir() {
                fs::create_dir(to).unwrap();
                let mut items: Vec<_> = fs::read_dir(from).unwrap().map(|item| item.unwrap().path()).collect();
                items.sort();
                send(&items.into_iter().map(|item| (item.clone(), to.join(item.file_name().unwrap()))).collect::<Vec<_>>(), stop)?;
                fs::remove_dir(from).unwrap();
            } else if from.ends_with(stop) {
                fs::write(to, "복사하다 만 내용").unwrap();
                return Err("다른 프로그램에서 열려 있습니다.".into());
            } else {
                fs::rename(from, to).unwrap();
            }
        }
        Ok(())
    }

    // 폴더를 옮기다 멈추면 파일이 양쪽에 나뉜다. 그래도 실행 취소를 하면 처음과 똑같아진다.
    #[test]
    fn a_half_moved_folder_can_be_put_back() {
        let desk = Desk::new(&[("가/메모.txt", "메모"), ("가/자료/1.txt", "1"), ("가/자료/속/2.txt", "2"), ("가/자료/속/3.txt", "3"), ("가/자료/속/4.txt", "4"), ("나/그대로.txt", "그대로")]);
        let before = desk.look();
        let error = desk.carry(&[("가/메모.txt", "나/메모.txt", false), ("가/자료", "나/자료", false)], |pairs| send(pairs, "3.txt")).unwrap_err();
        assert!(error.contains("열려 있습니다") && error.contains("실행 취소로 되돌릴 수 있습니다"), "{error}");
        let half = desk.look();
        assert_eq!((&*half["나/자료/속/2.txt"], &*half["가/자료/속/3.txt"], &*half["가/자료/속/4.txt"]), ("2", "3", "4"));
        for _ in 0..2 {
            desk.step("undo");
            assert_eq!(desk.look(), before);
            desk.step("redo");
            assert_eq!(desk.look(), half);
        }
    }

    // 있던 파일을 바꾸다 잠긴 파일에서 멈추면 그 파일이 바꾸려던 파일은 제자리에 그대로 있다.
    #[test]
    fn a_locked_file_never_costs_the_file_it_would_replace() {
        let desk = Desk::new(&[("가/1.txt", "새 1"), ("가/2.txt", "새 2"), ("나/1.txt", "옛 1"), ("나/2.txt", "옛 2")]);
        let before = desk.look();
        let error = desk.carry(&[("가/1.txt", "나/1.txt", true), ("가/2.txt", "나/2.txt", true)], |pairs| send(pairs, "2.txt")).unwrap_err();
        assert!(error.contains("실행 취소로 되돌릴 수 있습니다"), "{error}");
        let mut expected = before.clone();
        expected.remove("가/1.txt");
        expected.insert("나/1.txt".into(), "새 1".into());
        assert_eq!(desk.look(), expected);
        desk.step("undo");
        assert_eq!(desk.look(), before);
    }

    // 있던 파일을 휴지통으로 보낼 수 없으면 옮겨 온 새 파일을 원래 자리로 돌리고, 그럴 수도 없으면 번호를 붙여 남긴다.
    #[test]
    fn a_new_file_survives_when_it_cannot_take_its_place() {
        let desk = Desk::new(&[("가/표.txt", "새 표"), ("나/표.txt", "옛 표")]);
        let before = desk.look();
        fs::write(desk.root.join(trash::FOLDER), "폴더가 아님").unwrap();
        let items = [("가/표.txt", "나/표.txt", true)];
        let error = desk.carry(&items, |pairs| send(pairs, "없음")).unwrap_err();
        assert!(!error.contains("실행 취소"), "{error}");
        assert_eq!(desk.look(), before);
        // 옮긴 뒤 원래 드라이브가 빠졌다.
        let away = desk.root.join("가");
        let error = desk.carry(&items, |pairs| if away.exists() { send(pairs, "없음").map(|()| fs::remove_dir(&away).unwrap()) } else { Err("드라이브가 없습니다.".into()) }).unwrap_err();
        assert!(error.contains("‘표 (1).txt’"), "{error}");
        let after = desk.look();
        assert_eq!((after.len(), &*after["나/표.txt"], &*after["나/표 (1).txt"]), (3, "옛 표", "새 표"));
        desk.step("undo");
        assert_eq!(desk.look(), before);
        // 옮긴 사이에 다른 프로그램이 원래 자리에 같은 이름으로 저장했다. 다 옮겨 온 파일을 복사하다 만 것으로 보고 지우면 안 된다.
        let source = desk.root.join("가/표.txt");
        let error = desk.carry(&items, |pairs| send(pairs, "없음").map(|()| fs::write(&source, "다른 프로그램이 저장한 표").unwrap())).unwrap_err();
        assert!(error.contains("‘표 (1).txt’"), "{error}");
        let after = desk.look();
        assert_eq!((&*after["가/표.txt"], &*after["나/표.txt"], &*after["나/표 (1).txt"]), ("다른 프로그램이 저장한 표", "옛 표", "새 표"));
    }

    // 저장 창에서 ‘바꾸기’를 고른 뒤 다른 프로그램이 같은 파일을 저장해도 어느 쪽도 잃지 않는다.
    #[test]
    fn saving_never_drops_a_file_written_meanwhile() {
        let desk = Desk::new(&[("목록.csv", "옛 목록")]);
        let (target, trash) = (desk.root.join("목록.csv"), desk.root.join(trash::FOLDER));
        let now = || fs::read_to_string(&target).unwrap();
        let kept = |text: &str| fs::read_dir(&trash).unwrap().flatten().any(|item| fs::read_to_string(item.path()).is_ok_and(|content| content == text));
        // 새 목록을 쓰는 사이에 other를 저장한 다른 프로그램을 흉내 낸다.
        let save = |content: &str, other: Option<&str>| {
            save(&desk.engine, &target, |output| {
                fs::write(output, content).unwrap();
                other.map_or(Ok(()), |other| fs::write(&target, other).map_err(|error| error.to_string()))
            })
        };
        save("새 목록", Some("다른 프로그램의 목록")).unwrap();
        assert_eq!(now(), "새 목록");
        assert!(kept("다른 프로그램의 목록"));
        // 있던 파일을 휴지통으로 보낸 직후에 다른 프로그램이 그 자리에 저장했다.
        let ready = desk.root.join("준비.csv");
        fs::write(&ready, "더 새 목록").unwrap();
        let old = trash::put(&desk.engine, &target).unwrap();
        fs::write(&target, "그 사이 저장한 목록").unwrap();
        let error = put_down(&ready, &target, Some(old), Change::Created(target.clone()), &mut Log::default()).unwrap_err();
        assert!(error.contains("휴지통에 있습니다"), "{error}");
        assert_eq!(now(), "그 사이 저장한 목록");
        assert!(kept("새 목록"));
        // 휴지통을 쓸 수 없는 곳. 그 사이 바뀐 파일은 건드리지 않는다. Windows에서는 완전히 지울지 물어 거절한 때와 같다.
        fs::remove_dir_all(&trash).unwrap();
        fs::write(&trash, "폴더가 아님").unwrap();
        assert!(save("또 새 목록", Some("다른 사람이 고친 목록")).is_err());
        assert_eq!(now(), "다른 사람이 고친 목록");
        let result = save("마지막 목록", None);
        assert_eq!((result.is_ok(), &*now()), if cfg!(windows) { (false, "다른 사람이 고친 목록") } else { (true, "마지막 목록") });
        assert!(desk.look().keys().all(|path| !path.contains(".ed-work-")));
    }
}
