// 회사 환경 검증: 부서 기본 설정으로 준비하는 첫 실행, 다른 프로그램이 방금 만든 파일, 설정 내보내기·가져오기
(async () => {
  const kit = window.edKit("company");
  const { request, invoke, pause, until, verify, set, key, pane, rows, find, button, press, dialog, content, absolute, go, select, toast, shot, section } = kit;
  const page = document.documentElement;
  const fontScale = () => page.style.getPropertyValue("--user-font-scale");
  const roots = async () => (await request("init")).map((root) => root.name).sort();
  const favorites = async () => (await request("quickAccess", { action: "snapshot" })).favorites.map((item) => item.name).sort();
  const saved = (name) => [...document.querySelectorAll(".saved-preset .sidebar-folder")].find((item) => item.textContent.trim() === name);
  const boxes = () => [...dialog().querySelectorAll(".settings-picker fieldset > label")];
  const box = (label) => boxes().find((item) => item.querySelector("strong").textContent === label);
  // 설정 창을 열고 옮기기 단추를 누른다.
  async function openSettings(name) {
    if (!button(name)) document.querySelector('[aria-label="설정"]').click();
    await press(name);
  }
  // 파일 고르기 창 대신 입력칸에 파일을 넣는다.
  function give(text) {
    const data = new DataTransfer();
    data.items.add(new File([text], "설정.json", { type: "application/json" }));
    const input = document.querySelector('[aria-label="가져올 설정 파일"]');
    input.files = data.files;
    input.dispatchEvent(new Event("change", { bubbles: true }));
  }

  await section("부서 기본 설정으로 첫 실행", async () => {
    const choices = await until(() => { const found = [...document.querySelectorAll(".suggested-roots label")]; return found.length >= 3 && found; }, "추천 폴더", 30000);
    const [shared, closed, usual] = choices;
    verify("부서에서 정한 폴더를 맨 앞에 고른 채로 보여 줌", shared.textContent.includes("부서 지정") && shared.querySelector("input").checked && usual.textContent.includes("추천 문서"));
    verify("지금 열 수 없는 부서 폴더는 이유와 함께 표시", closed.textContent.includes("지금 열 수 없음") && closed.querySelector("input").disabled);
    await until(() => page.dataset.theme === "dark" && fontScale() === "1.2", "부서 기본 화면");
    const status = await invoke("desktop_control", { action: "status" });
    verify("화면·사용자 설정·검색 방식을 부서 기본값으로 시작", page.dataset.density === "compact" && status.defaultSearchMode === "normal" && document.querySelector('[aria-label="검색 방식"]').value === "normal");
    await pause(400);
    await shot("first-run");
    usual.querySelector("input").click();
    await press("선택한 폴더 연결 (1개)");
    const root = await kit.start();
    verify("고른 부서 폴더만 연결하고 탐색창에 엶", (await request("init")).length === 1 && !!find("공지.txt"));
    await until(async () => (await favorites()).includes("양식"), "부서 즐겨찾기");
    await until(() => !document.querySelector(".index-banner"), "색인 완료", 30000);
    saved("보고 문서").click();
    await until(() => document.querySelector('[aria-label="파일 검색"]').value === "보고서", "저장한 검색 실행");
    const found = await until(() => { const list = [...document.querySelectorAll(".search-table .file-row")]; return list.length && !document.querySelector(".search-table .loading") && list; }, "저장한 검색 결과");
    await until(() => document.querySelectorAll(".search-table .file-row").length === 1, "폴더 안에서만 찾기");
    verify("부서에서 정한 검색은 정한 폴더 안에서만 찾음", document.querySelector(".search-table .file-row").title.includes("2026 보고서.txt") && !!root && found.length > 0);
  });

  await section("방금 생긴 파일", async () => {
    await go("양식", "신청서.txt");
    // 시험 실행기가 이 요청을 보고 앱 밖에서 파일을 만든다.
    await request("smokeReport", { stage: "outside", path: absolute("양식/방금 받은 파일.txt"), content: "다른 프로그램이 저장함" });
    await until(async () => (await kit.list("양식")).includes("방금 받은 파일.txt"), "밖에서 파일 생성", 15000);
    verify("색인을 기다리지 않고 바로 내용을 읽음", (await content("양식/방금 받은 파일.txt")).includes("다른 프로그램이 저장함"));
    const started = performance.now();
    await until(() => find("방금 받은 파일.txt"), "새로고침 없이 표시", 15000);
    verify("새로고침하지 않아도 목록에 나타남", true, { 밀리초: Math.round(performance.now() - started) });
    await select("방금 받은 파일.txt");
    key(document.activeElement, "Enter");
    await until(async () => (await request("smokeOpens")).some((item) => String(item.path).endsWith("방금 받은 파일.txt") && item.accepted), "기본 앱으로 열기");
    verify("방금 생긴 파일을 Enter로 바로 엶", true);
    find("방금 받은 파일.txt").focus();
    key(document.activeElement, "F2");
    const name = await until(() => pane().querySelector(".rename-field input"), "이름 입력칸");
    set(name, "이름을 고친 파일.txt");
    await pause();
    key(name, "Enter");
    await until(async () => (await kit.list("양식")).includes("이름을 고친 파일.txt"), "이름 바꾸기");
    verify("방금 생긴 파일의 이름을 바로 바꿈", !(await kit.list("양식")).includes("방금 받은 파일.txt"));
  });

  let file;
  await section("설정 내보내기", async () => {
    kit.answerSave(absolute("내보낸 설정.json"));
    await openSettings("내보내기…");
    await until(() => dialog()?.querySelector(".settings-picker") && boxes().length, "내보낼 내용");
    verify("기본값에서 바꾼 설정과 옮길 폴더·검색·즐겨찾기를 보여 줌", box("화면 테마").textContent.includes("라이트 → 다크") && box("파일 목록 글자 크기").textContent.includes("100% → 120%") && !box("검색 영역 위치") && !!box("보고 문서") && !!box("양식"));
    await shot("export");
    dialog().querySelector('[aria-label="즐겨찾기 모두"]').click();
    await pause();
    const confirm = [...dialog().querySelectorAll("button")].find((item) => item.textContent.startsWith("내보내기 ("));
    confirm.click();
    await until(() => toast()?.textContent.includes("파일로 내보냈습니다"), "내보내기 알림");
    file = JSON.parse(await content("내보낸 설정.json"));
    verify("고른 내용만 읽기 쉬운 파일로 저장", file.app === "every-directory" && file.screen.theme === "dark" && file.preferences.fontScale === 120 && file.folders.length === 1 && file.favorites.length === 0 && file.savedSearches[0].folder.endsWith("보고"));
    verify("검색 기록과 클립보드 이력은 담지 않음", !/recent|clipboard-history|picks/.test(JSON.stringify(file)));
  });

  await section("설정 가져오기", async () => {
    // 파일 고르기 창은 운영체제 화면이라 단추만 확인하고, 고른 파일은 입력칸에 직접 넣는다.
    if (!dialog()) document.querySelector('[aria-label="설정"]').click();
    await until(() => button("가져오기…"), "가져오기 단추");
    give("엑셀 파일");
    await until(() => toast()?.classList.contains("error"), "잘못된 파일 알림");
    verify("설정 파일이 아니면 이유를 알리고 아무것도 바꾸지 않음", toast().textContent.includes("내보낸 .json 파일인지 확인하세요") && page.dataset.theme === "dark");
    verify("알림은 열려 있는 창보다 위에 보임", !!dialog() && toast().matches(":popover-open"));
    await pause(300);
    await shot("wrong-file");
    file.folders.push(absolute("").replace(/([\\/])[^\\/]+$/, "$1추천$1추천 문서"));
    file.screen.theme = "light";
    file.preferences.fontScale = 110;
    file.favorites = [absolute("보고")];
    file.savedSearches.push({ ...file.savedSearches[0], name: "가져온 검색", query: "공지", folder: undefined });
    give(JSON.stringify(file));
    await until(() => dialog()?.querySelector(".settings-picker") && boxes().length, "가져올 내용", 15000);
    verify("지금과 무엇이 달라지는지 보여 줌", box("화면 테마").textContent.includes("다크 → 라이트") && box("파일 목록 글자 크기").textContent.includes("120% → 110%"));
    verify("이미 연결한 폴더는 고르지 않음", boxes().filter((item) => item.querySelector("input").disabled && item.textContent.includes("연결됨")).length === 1);
    await shot("import");
    box("파일 목록 글자 크기").querySelector("input").click();
    await pause();
    [...dialog().querySelectorAll("button")].find((item) => item.textContent.startsWith("가져오기 (")).click();
    await until(() => page.dataset.theme === "light", "화면 테마 적용");
    await until(() => toast()?.textContent.includes("설정을 가져왔습니다"), "가져오기 알림", 30000);
    verify("고른 설정만 바꾸고 설정 창을 닫음", fontScale() === "1.2" && !dialog());
    verify("새 폴더를 연결하고 즐겨찾기와 저장한 검색을 더함", (await roots()).includes("추천 문서") && (await favorites()).join() === "보고,양식" && !!saved("가져온 검색") && !!saved("보고 문서"));
    await press("되돌리기", toast);
    await until(() => page.dataset.theme === "dark" && !saved("가져온 검색"), "설정 되돌리기");
    verify("알림의 단추로 가져오기 전 설정으로 되돌림", (await roots()).length === 2);
  });

  await section("부서 기본 설정 다시 적용", async () => {
    document.querySelector('[aria-label="설정"]').click();
    const theme = await until(() => dialog()?.querySelector('[aria-label="화면 테마"]'), "화면 테마");
    set(theme, "light");
    await until(() => page.dataset.theme === "light", "밝은 화면");
    button("부서 기본 설정…").scrollIntoView({ block: "center" });
    await pause(400);
    await shot("settings");
    await press("부서 기본 설정…");
    await until(() => dialog()?.querySelector(".settings-picker") && boxes().length, "부서 기본 설정 내용", 15000);
    verify("부서 기본 설정과 달라진 것만 보여 줌", !!box("화면 테마") && !box("파일 목록 글자 크기"));
    [...dialog().querySelectorAll("button")].find((item) => item.textContent.startsWith("가져오기 (")).click();
    await until(() => page.dataset.theme === "dark", "부서 기본 화면");
    verify("언제든 부서 기본 설정으로 돌아감", !dialog() && rows(1).length > 0);
  });

  await kit.finish();
})();
