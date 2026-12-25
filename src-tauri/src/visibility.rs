pub fn temporary(name: &str) -> bool {
    let name = name.to_lowercase();
    name.starts_with("~$")
        || name.starts_with(".~lock.")
        || name.starts_with(".#")
        || name.ends_with(".tmp")
        || name.ends_with(".temp")
        || name.ends_with(".swp")
        || name.ends_with(".swo")
}
pub fn recycle(path: &str) -> bool {
    path.split(['/', '\\']).any(|p| {
        [
            "$recycle.bin",
            "recycler",
            ".trash",
            ".trashes",
            ".every-directory-trash",
        ]
        .contains(&p.to_lowercase().as_str())
    })
}
// 폴더를 열어 보기만 해도 운영체제가 만드는 파일인지. 사용자가 넣은 것으로 세지 않는다.
pub fn system_file(name: &str) -> bool {
    [".ds_store", "desktop.ini", "thumbs.db"].contains(&name.to_lowercase().as_str()) || name.starts_with("._")
}
pub fn hidden_name(path: &str) -> bool {
    path.split(['/', '\\'])
        .any(|p| p.starts_with('.') && p != "." && p != "..")
}
