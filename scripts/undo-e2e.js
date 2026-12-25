// 되돌리기와 이름 충돌 E2E: 파일 작업을 화면에서 하고, 단축키·알림·메뉴로 되돌린 결과를 디스크에서 확인한다.
(async () => {
  const kit = window.edKit("undo");
  const { until, verify, set, key, command, find, dialog, press, list, operation, content, go, select, menu, toast, section, pause } = kit;
  const same = (left, right) => JSON.stringify([...left].sort()) === JSON.stringify([...right].sort());
  // 목록에서 이름을 바로 바꾼다.
  async function rename(from, to) {
    await select(from);
    key(find(from), "F2");
    const input = await until(() => kit.pane().querySelector(".rename-field input"), "이름 입력칸");
    set(input, to);
    await pause();
    key(input, "Enter");
    await until(async () => (await list("이름")).includes(to), `이름 바꾸기 ${to}`);
  }
  await kit.start();

  await section("이름 바꾸기 되돌리기", async () => {
    await go("이름", "가.txt");
    await rename("가.txt", "가 최종.txt");
    const button = await until(() => toast()?.querySelector(".toast-action"), "알림의 실행 취소 단추");
    verify("이름을 바꾸면 알림에 실행 취소 단추 표시", button.textContent.includes("실행 취소"));
    button.click();
    await until(async () => (await list("이름")).includes("가.txt"), "알림 단추로 되돌리기");
    verify("알림의 실행 취소를 누르면 원래 이름으로 돌아옴", !(await list("이름")).includes("가 최종.txt"));
    await until(() => find("가.txt"), "되돌린 이름이 목록에 표시");
    const redo = await until(() => toast()?.querySelector(".toast-action")?.textContent.includes("다시 실행") && toast(), "다시 실행 안내");
    verify("되돌린 뒤에는 다시 실행을 안내", !!redo);
    find("가.txt").focus();
    key(document.activeElement, "y", { ctrlKey: true });
    await until(async () => (await list("이름")).includes("가 최종.txt"), "다시 실행 단축키");
    verify("Ctrl+Y로 다시 실행", true);
    await until(() => find("가 최종.txt"), "다시 실행한 이름 표시");
    find("가 최종.txt").focus();
    key(document.activeElement, "z", command);
    await until(async () => (await list("이름")).includes("가.txt"), "실행 취소 단축키");
    verify("Ctrl/⌘+Z로 실행 취소", true);
  });

  await section("일괄 이름 바꾸기 되돌리기", async () => {
    const before = await list("일괄");
    await go("일괄", "사진 1.txt");
    await select(["사진 1.txt", "사진 2.txt", "사진 3.txt"]);
    await menu("사진 3.txt", "일괄 이름 변경");
    set(await until(() => document.querySelector('[aria-label="이름 접두사"]'), "일괄 이름 창"), "현장_");
    await until(() => document.querySelector(".rename-preview")?.textContent.includes("현장_사진 1"), "일괄 미리보기");
    await until(() => dialog().querySelector(".button.primary:not(:disabled)"), "적용 단추").then((item) => item.click());
    await until(async () => (await list("일괄")).every((name) => name.startsWith("현장_")), "일괄 이름 적용");
    await until(() => !dialog() && find("현장_사진 1.txt"), "바뀐 목록");
    find("현장_사진 1.txt").focus();
    key(document.activeElement, "z", command);
    await until(async () => same(await list("일괄"), before), "일괄 이름 되돌리기");
    verify("일괄 이름 변경 세 개를 한 번에 되돌림", true);
  });

  await section("삭제 되돌리기", async () => {
    await go("삭제", "지울 문서.txt");
    await select("지울 문서.txt");
    key(document.activeElement, "Delete");
    await until(() => dialog()?.querySelector(".button.danger"), "삭제 확인").then((item) => item.click());
    await until(async () => !(await list("삭제")).includes("지울 문서.txt"), "앱 휴지통으로 이동");
    await until(() => !dialog() && toast()?.querySelector(".toast-action"), "삭제 알림의 실행 취소");
    key(document.body, "z", command);
    await until(async () => (await list("삭제")).includes("지울 문서.txt"), "삭제 되돌리기");
    verify("삭제한 파일을 단축키 한 번으로 원래 자리에 복원", (await content("삭제/지울 문서.txt")) === "지울 내용");
    // 연결하지 않은 위치(이 PC)는 운영체제 휴지통으로 가며, 그것도 되돌린다.
    const outside = kit.absolute().replace(/[\\/][^\\/]+$/, (tail) => tail[0] + "색인 밖 폴더");
    await go(outside, "바깥 문서.txt");
    await select("바깥 문서.txt");
    key(document.activeElement, "Delete");
    await until(() => dialog()?.querySelector(".button.danger"), "운영체제 휴지통 확인").then((item) => item.click());
    await until(() => !dialog() && !find("바깥 문서.txt"), "운영체제 휴지통으로 이동");
    await until(() => toast()?.querySelector(".toast-action"), "운영체제 휴지통 알림의 실행 취소");
    key(document.body, "z", command);
    await until(() => find("바깥 문서.txt"), "운영체제 휴지통에서 되돌리기");
    verify("운영체제 휴지통으로 보낸 파일도 단축키로 복원", true);
  });

  await section("복사·이동·만들기 되돌리기", async () => {
    await operation("copy", ["옮기기/자료.txt"], { destination: { rootId: kit.root().id, path: "옮기기/대상" } });
    verify("복사 확인", (await list("옮기기/대상")).includes("자료.txt"));
    await operation("undo", []);
    verify("복사를 되돌리면 사본만 사라짐", !(await list("옮기기/대상")).includes("자료.txt") && (await list("옮기기")).includes("자료.txt"));
    await operation("move", ["옮기기/자료.txt"], { destination: { rootId: kit.root().id, path: "옮기기/대상" } });
    await operation("undo", []);
    verify("이동을 되돌리면 원래 폴더로 돌아옴", (await list("옮기기")).includes("자료.txt") && !(await list("옮기기/대상")).includes("자료.txt"));
    await go("옮기기", "자료.txt");
    await menu(undefined, "새로 만들기", "새 폴더");
    const input = await until(() => kit.pane().querySelector(".rename-field input"), "새 폴더 이름 입력칸");
    key(input, "Escape");
    const made = await until(async () => (await list("옮기기")).find((name) => name.startsWith("새 폴더")), "새 폴더");
    await pause(150);
    await menu(undefined, "실행 취소");
    await until(async () => !(await list("옮기기")).includes(made), "빈 곳 메뉴의 실행 취소");
    verify("빈 곳 오른쪽 단추 메뉴의 실행 취소로 새 폴더 만들기를 되돌림", true);
  });

  await section("막힌 실행 취소 건너뛰기", async () => {
    const at = (path) => ({ destination: { rootId: kit.root().id, path } });
    await operation("rename", ["이름/가.txt"], { name: "먼저 바꾼 이름.txt" });
    await operation("move", ["옮기기/자료.txt"], at("옮기기/대상"));
    await operation("mkfile", [], { ...at("옮기기"), name: "자료.txt" });
    // 새로 만든 파일을 되돌리기 목록에서 빼면, 옮긴 파일이 돌아갈 자리에 다른 파일이 있는 상태가 된다.
    await operation("skipUndo", []);
    await go("옮기기", "자료.txt");
    find("자료.txt").focus();
    key(document.activeElement, "z", command);
    const skip = await until(() => toast()?.classList.contains("error") && kit.button("이 작업 건너뛰기", toast()), "건너뛰기 단추");
    verify("되돌릴 자리에 다른 파일이 있으면 까닭과 건너뛰기 단추를 보여 줌", toast().textContent.includes("이미 존재하는 이름") && !!skip);
    verify("막힌 동안 두 파일 모두 그대로", (await list("옮기기")).includes("자료.txt") && (await list("옮기기/대상")).includes("자료.txt"));
    skip.click();
    const next = await until(() => toast()?.textContent.includes("건너뛰었습니다") && toast().querySelector(".toast-action"), "건너뛴 뒤 안내");
    next.click();
    await until(async () => (await list("이름")).includes("가.txt"), "앞 작업 되돌리기");
    verify("건너뛰면 그 앞의 작업을 되돌릴 수 있음", !(await list("이름")).includes("먼저 바꾼 이름.txt") && (await list("옮기기/대상")).includes("자료.txt"));
    await operation("trash", ["옮기기/자료.txt"]);
    await operation("move", ["옮기기/대상/자료.txt"], at("옮기기"));
  });

  // Windows에서는 폴더를 쓰기 금지로 만들 수 없다. 잠긴 파일에서 멈추는 경우는 Rust 시험(native_transfer_volumes)이 확인한다.
  if (kit.mac) await section("일부만 끝난 작업", async () => {
    await go("일부", "가 폴더");
    await select(["가 폴더", "나 잠긴 폴더"]);
    key(document.activeElement, "Delete");
    await until(() => dialog()?.querySelector(".button.danger"), "삭제 확인").then((item) => item.click());
    const undo = await until(() => toast()?.classList.contains("error") && kit.button("실행 취소", toast()), "오류 알림의 실행 취소 단추");
    verify("도중에 멈추면 까닭과 함께 끝난 항목을 되돌리는 단추를 보여 줌", toast().textContent.includes("나 잠긴 폴더") && !dialog() && !(await list("일부")).includes("가 폴더"));
    undo.click();
    await until(async () => (await list("일부")).includes("가 폴더"), "끝난 항목 되돌리기");
    verify("그 단추로 먼저 끝난 항목을 되돌림", (await content("일부/가 폴더/속.txt")) === "속");
  });

  // 두 탐색창 사이로 복사해 충돌 창을 띄우고 처리 방법을 고른다.
  async function collide(name, choice, all = true) {
    await go("충돌/받은 폴더", "기존.txt", 2);
    await go("충돌", name, 1);
    await select(name, 1);
    key(document.activeElement, "F5", { shiftKey: !kit.mac });
    await until(() => dialog()?.querySelector(".button.primary:not(:disabled)"), "복사 확인 창").then((item) => item.click());
    const conflict = await until(() => document.querySelector("dialog.conflict-dialog[open]"), "이름 충돌 창");
    if (all) await press(choice, conflict);
    await until(() => !document.querySelector("dialog.conflict-dialog[open]"), "충돌 창 닫힘");
    return conflict;
  }

  await section("이름 충돌 처리", async () => {
    await go("충돌/받은 폴더", "기존.txt", 2);
    await go("충돌", "보고서.txt", 1);
    await select("보고서.txt", 1);
    key(document.activeElement, "F5", { shiftKey: !kit.mac });
    await until(() => dialog()?.querySelector(".button.primary:not(:disabled)"), "복사 확인 창").then((item) => item.click());
    const conflict = await until(() => document.querySelector("dialog.conflict-dialog[open]"), "이름 충돌 창");
    verify("충돌 창에 바꾸기·둘 다 보관·건너뛰기와 양쪽 크기·날짜 표시", ["바꾸기", "둘 다 보관", "건너뛰기", "취소"].every((text) => kit.button(text, conflict)) && conflict.textContent.includes("더 최신"));
    verify("충돌 창이 떠 있는 동안 기존 파일은 그대로", (await content("충돌/받은 폴더/보고서.txt")) === "예전 내용");
    await press("취소", conflict);
    await until(() => !dialog() || !document.querySelector("dialog.conflict-dialog[open]"), "충돌 취소");
    verify("취소하면 아무것도 바뀌지 않음", same(await list("충돌/받은 폴더"), ["기존.txt", "보고서.txt"]) && (await content("충돌/받은 폴더/보고서.txt")) === "예전 내용");
    if (dialog()) dialog().dispatchEvent(new Event("cancel", { cancelable: true }));
    await until(() => !dialog(), "복사 창 닫힘");
  });

  await section("바꾸기와 되돌리기", async () => {
    await collide("보고서.txt", "바꾸기");
    await until(async () => (await content("충돌/받은 폴더/보고서.txt")) === "새 내용", "바꾸기 적용");
    verify("바꾸기는 새 내용으로 덮고 이름을 늘리지 않음", same(await list("충돌/받은 폴더"), ["기존.txt", "보고서.txt"]));
    await until(() => !dialog(), "전송 창 닫힘");
    key(document.body, "z", command);
    await until(async () => (await content("충돌/받은 폴더/보고서.txt")) === "예전 내용", "바꾸기 되돌리기");
    verify("바꾸기를 되돌리면 덮였던 원래 파일이 돌아옴", true);
  });

  await section("둘 다 보관·건너뛰기", async () => {
    await collide("보고서.txt", "둘 다 보관");
    await until(async () => (await list("충돌/받은 폴더")).includes("보고서 (1).txt"), "둘 다 보관");
    verify("둘 다 보관은 번호를 붙여 두 파일을 모두 남김", (await content("충돌/받은 폴더/보고서.txt")) === "예전 내용" && (await content("충돌/받은 폴더/보고서 (1).txt")) === "새 내용");
    await until(() => !dialog(), "전송 창 닫힘");
    await collide("보고서.txt", "건너뛰기");
    await until(() => !dialog(), "건너뛴 뒤 창 닫힘");
    verify("건너뛰기는 두 폴더를 그대로 둠", same(await list("충돌/받은 폴더"), ["기존.txt", "보고서 (1).txt", "보고서.txt"]) && (await content("충돌/받은 폴더/보고서.txt")) === "예전 내용");
  });

  // 느린 PC나 네트워크 폴더에서는 작업 하나가 끝나기 전에 목록이 여러 번 다시 온다.
  await section("조금씩 바뀌는 목록", async () => {
    const chosen = (name) => find(name)?.classList.contains("selected");
    const rename = (numbers) => operation("batchRename", numbers.map((number) => `차례로/나${number}.txt`), { names: numbers.map((number) => `가${number}.txt`) });
    await go("차례로", "나1.txt");
    await select("나1.txt");
    await rename([1, 2, 3]);
    await until(() => find("가3.txt") && chosen("나4.txt"), "절반만 바뀐 목록");
    await rename([4, 5]);
    await until(() => find("가5.txt") && !find("나5.txt") && kit.pane().querySelector(".file-row.selected"), "모두 바뀐 목록");
    verify("목록이 여러 번에 나뉘어 바뀌어도 처음 고른 자리를 지킴", chosen("가1.txt"), kit.pane().querySelector(".file-row.selected .file-name")?.textContent);
  });

  await section("많은 파일을 한꺼번에", async () => {
    const [from, to] = ["많은 파일", "많은 파일 받을 곳"];
    const count = async (folder) => (await list(folder)).length;
    // 작업을 시작하고 디스크가 바뀔 때까지 걸린 시간을 잰다.
    async function timed(start, done, label) {
      const began = performance.now();
      await start();
      await until(done, label, 30000);
      return `${((performance.now() - began) / 1000).toFixed(1)}초`;
    }
    const undo = () => key(document.body, "z", command);
    await go(to, "안내.txt", 2);
    await go(from, "IMG_0001.txt", 1);
    await select("IMG_0001.txt", 1);
    key(document.activeElement, "a", command);
    await until(() => kit.pane(1).querySelector(".selection-count")?.textContent.includes("1,200개 선택"), "모두 선택");
    key(document.activeElement, "F5", { shiftKey: !kit.mac });
    const start = await until(() => dialog()?.querySelector(".button.primary:not(:disabled)"), "복사 확인 창");
    const copied = await timed(() => start.click(), async () => (await count(to)) === 1201, "1,200개 복사");
    await until(() => !dialog() && toast()?.querySelector(".toast-action"), "복사 끝");
    const back = await timed(undo, async () => (await count(to)) === 1, "복사 되돌리기");
    verify(`1,200개를 한 번에 복사하고 되돌림(복사 ${copied}, 되돌리기 ${back})`, true);
    // 바뀐 뒤에도 고른 항목이 그대로 남아 이어서 작업할 수 있어야 한다.
    await until(() => kit.pane(1).querySelector(".selection-count")?.textContent.includes("1,200개 선택"), "선택 유지");
    await menu("IMG_0001.txt", "일괄 이름 변경");
    const prefix = await until(() => document.querySelector('[aria-label="이름 접두사"]'), "일괄 이름 창");
    const shown = await timed(() => set(prefix, "현장_"), () => document.querySelector(".rename-preview")?.textContent.includes("현장_IMG_0001"), "일괄 미리보기");
    const apply = await until(() => dialog().querySelector(".button.primary:not(:disabled)"), "적용 단추");
    const renamed = await timed(() => apply.click(), async () => (await list(from)).every((name) => name.startsWith("현장_")), "1,200개 이름 변경");
    await until(() => !dialog() && find("현장_IMG_0001.txt", 1), "바뀐 목록");
    await timed(undo, async () => (await list(from)).every((name) => name.startsWith("IMG_")), "이름 되돌리기");
    verify(`1,200개 이름을 한 번에 바꾸고 되돌림(미리보기 ${shown}, 적용 ${renamed})`, true);
    await until(() => find("IMG_0001.txt", 1), "되돌린 목록");
    await select("IMG_0001.txt", 1);
    key(document.activeElement, "a", command);
    await until(() => kit.pane(1).querySelector(".selection-count")?.textContent.includes("1,200개 선택"), "다시 모두 선택");
    key(document.activeElement, "Delete");
    const confirm = await until(() => dialog()?.querySelector(".button.danger"), "삭제 확인");
    const removed = await timed(() => confirm.click(), async () => (await count(from)) === 0, "1,200개 삭제");
    await until(() => !dialog() && toast()?.querySelector(".toast-action"), "삭제 끝");
    const restored = await timed(undo, async () => (await count(from)) === 1200, "삭제 되돌리기");
    verify(`1,200개를 한 번에 지우고 되돌림(삭제 ${removed}, 되돌리기 ${restored})`, true);
  });

  await kit.finish();
})();
