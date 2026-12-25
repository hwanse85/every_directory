// 키보드 커서 유지·OS 아이콘·정렬/보기 메뉴·클립보드 종류 탭·빠른 검색 창 확대를 실제 WebView에서 검증한다(Windows·macOS 공용).
(async()=>{
  const invoke=window.__TAURI_INTERNALS__.invoke;
  const report={suite:'ux',platform:navigator.platform,passed:false,tests:[],errors:[]};
  const until=async(check,label,ms=15000)=>{const end=Date.now()+ms;while(Date.now()<end){const value=await check();if(value)return value;await new Promise(r=>setTimeout(r,40));}throw new Error(`시간 초과: ${label}`);};
  const pause=(ms=150)=>new Promise(r=>setTimeout(r,ms));
  const verify=(name,value)=>{if(!value)throw new Error(name);report.tests.push({name,passed:true});};
  const set=(input,value)=>{Object.getOwnPropertyDescriptor(input instanceof HTMLSelectElement?HTMLSelectElement.prototype:HTMLInputElement.prototype,'value').set.call(input,value);input.dispatchEvent(new Event(input instanceof HTMLSelectElement?'change':'input',{bubbles:true}));};
  const key=(target,key,props={})=>target.dispatchEvent(new KeyboardEvent('keydown',{key,bubbles:true,cancelable:true,...props}));
  const clip=(action,id)=>invoke('clipboard_control',{action,id:id??null,destination:null,query:null});
  const pane=n=>document.querySelectorAll('.explorer-pane')[n-1];
  const rows=(n=1)=>[...(pane(n)?.querySelectorAll('.file-row')??[])];
  const nameOf=row=>row?.querySelector('.file-name > span:not(.file-icon)')?.textContent;
  const row=(text,n=1)=>rows(n).find(item=>nameOf(item)===text);
  const crumbs=(n=1)=>pane(n)?.querySelector('.breadcrumbs')?.textContent??'';
  // 목록을 다시 불러오는 동안은 파일 작업 단축키가 잠기므로 준비될 때까지 기다린다.
  const ready=async()=>{
    // 파일 감시의 후속 갱신까지 끝난 상태를 기다린다. 잠깐 활성화된 한 프레임을 준비 완료로 오인하지 않는다.
    let since;
    await until(()=>{
      const available=!pane(1).querySelector('.explorer-footer .spin')&&!pane(1).querySelector('.file-action-bar [title="붙여넣기 · Ctrl/⌘ V"]')?.disabled;
      if(!available){since=undefined;return false;}
      since??=Date.now();return Date.now()-since>=200;
    },'파일 작업 준비');
  };
  const focused=()=>document.activeElement?.classList?.contains('file-row')?nameOf(document.activeElement):undefined;
  const selectedAndFocused=name=>focused()===name&&row(name)?.classList.contains('selected');
  try{
    await until(()=>row('가 폴더'),'앱 초기화');
    const root=(await invoke('ed_request',{kind:'init',payload:{}}))[0];

    // 1. 폴더 진입·상위 이동·뒤로 가기 후에도 키보드 커서가 목록에 남는다.
    const folder=row('가 폴더');folder.click();folder.focus();key(folder,'Enter');
    await until(()=>crumbs().endsWith('가 폴더')&&focused()==='하위','폴더 진입 후 첫 항목 초점');
    verify('Enter로 폴더에 들어가면 첫 항목에 키보드 초점만 두고 선택·체크하지 않음',!document.activeElement.classList.contains('selected')&&!pane(1).querySelector('.file-row.selected')&&![...pane(1).querySelectorAll('.file-checkbox')].some(box=>box.checked));
    verify('파일 목록의 Tab 정지점은 하나',pane(1).querySelectorAll('.file-row[tabindex="0"]').length===1);
    key(document.activeElement,'ArrowDown');await until(()=>row('하위')?.classList.contains('selected'),'첫 방향키 선택');
    verify('초점만 있는 상태에서 첫 ↓는 초점 항목을 선택',focused()==='하위');
    key(document.activeElement,'Backspace');
    await until(()=>!crumbs().endsWith('가 폴더')&&selectedAndFocused('가 폴더'),'상위 이동 후 원래 폴더 초점');
    verify('Backspace로 상위로 오면 방금 나온 폴더를 선택하고 초점 유지',row('가 폴더').classList.contains('selected'));
    key(document.activeElement,'ArrowLeft',{altKey:true});
    await until(()=>crumbs().endsWith('가 폴더')&&focused()==='하위','Alt+← 뒤로 이동 후 초점');
    verify('Alt+← 뒤로 이동 후에도 목록 초점 유지',true);
    key(document.activeElement,'ArrowUp',{altKey:true});
    await until(()=>selectedAndFocused('가 폴더'),'Alt+↑ 상위 이동 후 초점');
    verify('Alt+↑ 상위 이동 후 방금 나온 폴더 선택',row('가 폴더').classList.contains('selected'));
    row('가 폴더').dispatchEvent(new MouseEvent('dblclick',{bubbles:true}));
    await until(()=>crumbs().endsWith('가 폴더')&&focused()==='하위','더블클릭 진입 후 초점');
    verify('더블클릭으로 들어가도 첫 항목에 초점',true);
    key(document.activeElement,'Backspace');await until(()=>selectedAndFocused('가 폴더'),'상위 복귀');
    key(document.activeElement,'ArrowDown');await until(()=>focused()==='나 폴더','방향키 이동');
    const filter=pane(1).querySelector('.folder-filter input');
    verify('현재 폴더 검색 상자는 주소줄 오른쪽에 위치',!!filter.closest('.explorer-navigation'));
    filter.focus();key(filter,'ArrowDown');await until(()=>focused(),'검색 상자에서 ↓');
    verify('현재 폴더 검색 상자에서 ↓로 목록 진입',pane(1).querySelector('.file-scroll').contains(document.activeElement));

    // 2. 삭제·이름 바꾸기 뒤 선택이 사라지지 않는다.
    await ready();const victim=row('사 삭제용.txt');victim.click();victim.focus();await until(()=>selectedAndFocused('사 삭제용.txt'),'삭제 대상 선택');await ready();key(victim,'Delete');
    const trash=await until(()=>document.querySelector('dialog[open] .button.danger'),'삭제 확인');trash.click();
    await until(()=>!row('사 삭제용.txt')&&selectedAndFocused('아 이름변경.txt'),'삭제 후 다음 항목 초점',20000);
    verify('삭제하면 같은 자리의 다음 항목을 선택하고 초점 유지',row('아 이름변경.txt').classList.contains('selected'));
    await ready();const renameTarget=row('아 이름변경.txt');renameTarget.focus();key(renameTarget,'F2');
    const name=await until(()=>pane(1).querySelector('.rename-field input'),'목록 안 이름 입력칸');
    set(name,'아 바뀐 이름.txt');key(name,'Enter');
    await until(()=>selectedAndFocused('아 바뀐 이름.txt'),'이름 변경 후 초점',20000);
    verify('이름을 바꾸면 새 이름 항목을 선택하고 초점 유지',row('아 바뀐 이름.txt').classList.contains('selected'));

    await ready();key(row('아 바뀐 이름.txt'),'n',{ctrlKey:true,metaKey:true,shiftKey:true});
    const folderName=await until(()=>pane(1).querySelector('.rename-field input'),'새 폴더 이름 입력칸');
    set(folderName,'차 새 폴더');key(folderName,'Enter');
    await until(()=>selectedAndFocused('차 새 폴더'),'새 폴더 선택',20000);
    verify('새 폴더를 만들면 목록에서 새 폴더를 선택하고 초점',row('차 새 폴더').classList.contains('selected'));

    // 3. 검색창 Tab은 탐색창 1 → 2 → 검색창 순서로 이동한다.
    const pressTab=(shift=false)=>{const event=new KeyboardEvent('keydown',{key:'Tab',shiftKey:shift,bubbles:true,cancelable:true});document.activeElement.dispatchEvent(event);return event.defaultPrevented;};
    const region=()=>document.activeElement===document.querySelector('[aria-label="파일 검색"]')?'search':document.activeElement?.closest?.('.explorer-pane')?.getAttribute('aria-label');
    document.querySelector('[aria-label="파일 검색"]').focus();const order=[region()];
    for(let n=0;n<3;n++){pressTab();await pause(80);order.push(region());}
    pressTab(true);await pause(80);order.push(region());
    report.tabOrder=order;
    verify('검색창 Tab은 탐색창 1 → 탐색창 2 → 검색창 순서로 이동',order.slice(0,4).join('>')==='search>탐색창 1>탐색창 2>search');
    verify('Shift+Tab은 반대 방향으로 이동',order[4]==='탐색창 2');
    verify('Tab으로 옮긴 탐색창이 활성 탐색창',pane(2).classList.contains('active'));

    // 3-1. 검색창 ↓로 결과 목록에 들어간다.
    const search=document.querySelector('[aria-label="파일 검색"]');search.focus();set(search,'마 보고서');
    await until(()=>{const found=[...document.querySelectorAll('.search-table .file-row')];return found.length===1&&nameOf(found[0])?.includes('마 보고서');},'검색 결과');
    const places=()=>[...document.querySelectorAll('.explorer-pane .breadcrumbs')].map(item=>item.textContent).join('|');const placesBefore=places();
    key(search,'ArrowDown');await until(()=>document.activeElement?.closest?.('.search-table')&&document.activeElement.classList.contains('selected'),'검색 결과 초점');
    verify('검색창에서 ↓로 첫 검색 결과에 선택과 초점',document.activeElement.classList.contains('selected')&&nameOf(document.activeElement)==='마 보고서.pdf');
    // 기본값(따라가기 꺼짐)에서는 선택해도 활성 탐색창 위치가 그대로다.
    const before=await invoke('preferences_control',{next:null});
    verify('검색 결과 선택 시 탐색창 따라가기 기본값은 꺼짐',before.followSearchSelection===false);
    await pause(400);
    verify('따라가기 꺼짐: 검색 결과를 선택해도 탐색창 위치 유지',places()===placesBefore);
    // 3-2. Tab은 검색창과 목록 사이를 바로 오가므로, 그 밖의 단추에는 F10으로 간다.
    const area=()=>['.search-refinements','.file-action-bar','.app-header','.sidebar','.file-scroll'].find(selector=>document.activeElement?.closest(selector));
    search.focus();const stops=[];for(let n=0;n<4;n++){key(document.activeElement,'F10');stops.push(area());}
    verify('F10은 검색 조건 → 위쪽 도구 → 사이드바 → 탐색창 목록 순서로 이동',stops.join()==='.search-refinements,.app-header,.sidebar,.file-scroll');
    key(document.activeElement,'F10');verify('목록에서 F10은 그 탐색창의 정렬·보기 단추 줄로 이동',area()==='.file-action-bar');
    // Shift+F10은 오른쪽 클릭 메뉴를 여는 키이므로 막거나 초점을 옮기지 않는다.
    search.focus();verify('검색창의 Shift+F10은 운영체제의 메뉴 키로 남겨 둠',key(search,'F10',{shiftKey:true})&&document.activeElement===search);
    // 화면의 모든 조작에 닿는지 따라가 본다. 앱이 가로채지 않은 Tab은 화면에 놓인 순서대로 앞뒤 조작으로 간다.
    const controls=()=>[...document.querySelectorAll('button,a[href],input,select,textarea,[tabindex]')].filter(item=>!item.disabled&&item.tabIndex>=0&&!item.closest('[inert]')&&item.getClientRects().length&&getComputedStyle(item).visibility==='visible');
    const missed=keys=>{
      const seen=new Set([search]);
      for(const item of seen)for(const [name,shiftKey] of keys){
        item.focus();const free=key(item,name,{shiftKey}),all=controls();
        seen.add(free&&name==='Tab'?all[(all.indexOf(item)+(shiftKey?-1:1)+all.length)%all.length]:document.activeElement);
      }
      return controls().filter(item=>!seen.has(item)).map(item=>item.getAttribute('aria-label')||item.title||item.textContent.trim().slice(0,30));
    };
    report.reach={controls:controls().length,tabOnly:missed([['Tab',false],['Tab',true]]).length,missed:missed([['Tab',false],['Tab',true],['F10',false]])};
    verify('검색창에서 시작해 Tab과 F10만으로 화면의 모든 조작에 닿음',report.reach.controls>60&&!report.reach.missed.length);
    // 설정을 켜면 검색 결과 선택이 활성 탐색창 위치를 옮긴다. 설정 알림이 화면에 닿을 때까지 다시 누른다.
    await invoke('preferences_control',{next:{...before,followSearchSelection:true}});
    await until(()=>{if(!crumbs().endsWith('가 폴더')&&row('가 폴더'))return true;document.querySelector('.search-table .file-row')?.click();return false;},'검색 결과 위치 표시');
    verify('따라가기 켜짐: 검색 결과 선택 시 활성 탐색창이 그 위치로 이동',true);
    await pause(1200);
    verify('따라가기 켜짐: 위치를 옮긴 뒤에도 검색 결과 선택 유지',document.querySelector('.search-table .file-row')?.classList.contains('selected'));
    set(search,'');

    // 3-2. 검색 영역 접기·펼치기: 접어도 검색어·결과·선택을 유지하고, 접힌 동안 Tab은 탐색창끼리만 돈다.
    const searchToggle=document.querySelector('.search-toggle');const shown=()=>searchToggle.getAttribute('aria-pressed')==='true';
    const savedVisible=()=>JSON.parse(sessionStorage.getItem('ed:searchVisible')??localStorage.getItem('ed:searchVisible')??'null');
    verify('검색 영역 스위치는 도구 막대 맨 앞에 켜짐으로 표시',shown()&&document.querySelector('.workspace-actions').firstElementChild===searchToggle&&searchToggle.textContent.includes('검색'));
    // 접기 검사는 기본값(따라가기 꺼짐)에서 한다.
    await invoke('preferences_control',{next:{...before,followSearchSelection:false}});await pause(600);
    set(search,'마 보고서');await until(()=>document.querySelectorAll('.search-table .file-row').length===1,'접기 전 검색 결과');
    const firstResult=()=>document.querySelector('.search-table .file-row');
    await until(()=>{if(firstResult()?.classList.contains('selected'))return true;firstResult()?.click();return false;},'접기 전 검색 결과 선택');
    // 검색과 무관한 설정(글자 크기)을 바꿔도 검색을 다시 돌리지 않아 선택이 남는다.
    await invoke('preferences_control',{next:{...before,followSearchSelection:false,fontScale:110}});
    await until(()=>document.documentElement.style.getPropertyValue('--user-font-scale')==='1.1','글자 크기 설정 반영');await pause(800);
    verify('검색과 무관한 설정을 바꿔도 검색 결과 선택 유지',firstResult()?.classList.contains('selected'));
    await invoke('preferences_control',{next:{...before,followSearchSelection:false}});await pause(600);
    const explorersWidth=document.querySelector('.explorers-section').getBoundingClientRect().width;
    search.focus();key(search,'F',{ctrlKey:true,metaKey:true,shiftKey:true});
    await until(()=>!shown()&&document.querySelector('.search-rail'),'Ctrl/⌘+Shift+F로 검색 영역 접기');
    verify('검색 영역을 접으면 탐색창이 넓어지고 가장자리에 ‘검색 열기’ 띠 표시',getComputedStyle(document.querySelector('.search-panel')).display==='none'&&document.querySelector('.explorers-section').getBoundingClientRect().width>explorersWidth+200&&document.querySelector('.search-rail').textContent.includes('검색 열기'));
    verify('검색 안에서 접으면 초점을 활성 탐색창 목록으로 옮김',!!document.activeElement?.closest?.('.explorer-pane'));
    verify('접힌 띠에 유지 중인 검색 결과 개수 표시',document.querySelector('.search-rail-badge')?.textContent==='1');
    verify('검색 영역 표시 상태를 저장',savedVisible()===false);
    const hiddenOrder=[region()];for(let n=0;n<3;n++){pressTab();await pause(80);hiddenOrder.push(region());}
    report.hiddenTabOrder=hiddenOrder;
    verify('검색 영역을 접으면 Tab은 탐색창끼리만 순환',hiddenOrder.every(item=>item?.startsWith('탐색창'))&&new Set(hiddenOrder).size===2);
    document.querySelector('.search-rail').click();
    await until(()=>shown()&&document.activeElement===search,'띠로 검색 영역 펼치기');
    await pause(300);
    verify('‘검색 열기’ 띠로 펼치면 입력칸에 초점, 검색어와 결과 유지',search.value==='마 보고서'&&document.querySelectorAll('.search-table .file-row').length===1);
    verify('펼친 뒤에도 접기 전 검색 결과 선택 유지',firstResult()?.classList.contains('selected'));
    document.querySelector('.search-hide-button').click();await until(()=>!shown(),'숨기기 단추로 접기');
    key(document.body,'k',{ctrlKey:true,metaKey:true});
    await until(()=>shown()&&document.activeElement===search,'Ctrl/⌘+K로 검색 영역 펼치기');
    verify('검색 입력 줄의 숨기기 단추로 접고 Ctrl/⌘+K로 다시 펼쳐 입력칸으로 이동',savedVisible()===true);
    searchToggle.click();await until(()=>!shown(),'도구 막대 스위치로 접기');
    searchToggle.click();await until(()=>shown(),'도구 막대 스위치로 펼치기');
    verify('도구 막대 검색 스위치로 접고 펼치기',!document.querySelector('.search-rail'));
    set(search,'');

    // 4. 운영체제 탐색기와 같은 파일 아이콘을 불러온다.
    report.icons=()=>[...pane(1).querySelectorAll('.file-icon')].slice(0,6).map(icon=>({cls:icon.className,img:icon.querySelector('img')?.src,complete:icon.querySelector('img')?.complete,width:icon.querySelector('img')?.naturalWidth}));
    await until(()=>pane(1).querySelectorAll('.file-icon.native img').length>=4,'OS 아이콘 표시');
    const images=[...pane(1).querySelectorAll('.file-icon.native img')];
    verify('목록 아이콘은 운영체제 아이콘(edicon)을 실제로 불러옴',images.every(img=>img.complete&&img.naturalWidth>=16&&img.src.includes('edicon')));
    const iconOf=text=>row(text)?.querySelector('.file-icon img')?.src;
    verify('폴더·텍스트·엑셀은 형식별 OS 아이콘을 각각 요청',new Set([iconOf('가 폴더'),iconOf('다 문서.txt'),iconOf('라 계산.xlsx')]).size===3);
    verify('같은 형식의 파일은 하나의 공용 아이콘 주소를 공유',iconOf('다 문서.txt')===iconOf('자 마지막.txt'));

    // 5. 정렬·보기 메뉴(Windows 11 명령 막대)
    const [sortButton,viewButton]=pane(1).querySelectorAll('.flyout-trigger');
    verify('명령 막대에 정렬·보기 메뉴 단추',sortButton?.textContent.includes('정렬')&&viewButton?.textContent.includes('보기'));
    verify('자세히·아이콘 보기 전환은 상태 표시줄 오른쪽',!!pane(1).querySelector('.explorer-footer [aria-label="목록 보기"]')&&!!pane(1).querySelector('.explorer-footer [aria-label="격자 보기"]'));
    const current=pane(1).querySelector('.breadcrumbs > span:last-child button')??pane(1).querySelector('.breadcrumbs > button');const crumbBox=pane(1).querySelector('.breadcrumbs').getBoundingClientRect(),currentBox=current.getBoundingClientRect();
    verify('주소줄은 현재 폴더 이름을 잘리지 않는 위치에 표시',currentBox.right<=crumbBox.right+1&&currentBox.width>0);
    viewButton.click();await pause();
    verify('보기 단추는 메뉴 패널을 연다',viewButton.getAttribute('aria-expanded')==='true'&&!viewButton.nextElementSibling.hidden);
    const view=pane(1).querySelector('[aria-label="탐색창 1 보기 종류"]');set(view,'icons-large');
    await until(()=>pane(1).querySelector('.file-table').dataset.view==='icons-large','큰 아이콘 보기');
    const thumbnail=await until(()=>row('바 그림.png')?.querySelector('.file-icon.thumbnail img'),'이미지 미리보기 그림');
    verify('큰 아이콘 보기의 이미지 파일은 원본 파일 미리보기 그림을 사용',/edfile/.test(thumbnail.src)&&thumbnail.loading==='lazy');
    // 숨긴 검증 창은 화면을 그리지 않아 지연 로딩이 시작되지 않으므로, 즉시 로딩으로 바꿔 주소가 실제 그림을 주는지 확인한다.
    thumbnail.loading='eager';await until(()=>thumbnail.complete&&thumbnail.naturalWidth>0,'미리보기 그림 불러오기');
    verify('미리보기 주소(edfile·수정 시각)가 실제 그림을 제공',thumbnail.naturalWidth===96);
    set(view,'list');view.focus();key(view,'Escape');await pause();
    verify('Esc로 보기 메뉴를 닫고 단추로 초점 복귀',viewButton.nextElementSibling.hidden&&document.activeElement===viewButton);
    sortButton.click();await pause();document.activeElement?.blur?.();key(document.body,'Escape');await pause();
    verify('마우스로 연 메뉴도 Esc로 닫기',sortButton.nextElementSibling.hidden);
    sortButton.click();await pause();const sort=pane(1).querySelector('[aria-label="탐색창 1 정렬 기준"]');set(sort,'size');await pause();
    verify('정렬 메뉴에서 크기순 정렬 적용',pane(1).querySelector('[role="columnheader"][data-column="size"]').getAttribute('aria-sort')!=='none');
    set(sort,'name');document.body.dispatchEvent(new PointerEvent('pointerdown',{bubbles:true}));await pause();
    verify('메뉴 바깥을 누르면 정렬 메뉴 닫기',sortButton.nextElementSibling.hidden);
    // Windows WebView2는 창 크기가 그대로인데도 resize를 보낸다. 그때 열린 정렬·보기·도구 메뉴가 닫히면 클릭해도 반응이 없는 것처럼 보인다.
    for(const [trigger,label] of [[sortButton,'정렬'],[viewButton,'보기']]){
      trigger.click();await pause();window.dispatchEvent(new Event('resize'));await pause();
      verify(`크기 변화 없는 resize에도 ${label} 메뉴 유지`,trigger.getAttribute('aria-expanded')==='true'&&!trigger.nextElementSibling.hidden);
      document.body.dispatchEvent(new PointerEvent('pointerdown',{bubbles:true}));await pause();
    }
    pane(1).querySelector('[aria-label="추가 파일 도구"]').click();await pause();window.dispatchEvent(new Event('resize'));await pause();
    verify('크기 변화 없는 resize에도 도구 메뉴 유지',!!document.querySelector('.file-context-menu'));
    key(document.activeElement??document.body,'Escape');document.body.dispatchEvent(new PointerEvent('pointerdown',{bubbles:true}));await pause();

    // 5-1. 탐색창이 3개 이상이어도 보기 메뉴가 잘리지 않고 트리를 켤 수 있다.
    const paneCount=document.querySelector('[aria-label="탐색창 개수"]');set(paneCount,'3');await until(()=>document.querySelectorAll('.explorer-pane').length===3,'탐색창 세 개');
    for(const n of [1,2,3]){
      const trigger=pane(n).querySelectorAll('.flyout-trigger')[1];trigger.click();await pause();
      const panel=trigger.nextElementSibling.getBoundingClientRect();
      verify(`탐색창 ${n}의 보기 메뉴가 화면 안에 모두 표시`,panel.top>=0&&panel.bottom<=innerHeight&&panel.height>0);
      document.body.dispatchEvent(new PointerEvent('pointerdown',{bubbles:true}));await pause();
    }
    const thirdTree=pane(3).querySelector('[aria-label="폴더 트리 표시"]');
    verify('세 번째 탐색창에도 트리 단추가 보임',thirdTree.getBoundingClientRect().width>0);
    if(thirdTree.getAttribute('aria-pressed')!=='true')thirdTree.click();
    await until(()=>pane(3).querySelector('.folder-tree [role="treeitem"]'),'세 번째 탐색창 트리');
    verify('탐색창이 3개일 때 세 번째 탐색창의 폴더 트리 표시',pane(3).querySelector('.folder-tree').getBoundingClientRect().width>40);
    set(paneCount,'2');await until(()=>document.querySelectorAll('.explorer-pane').length===2,'탐색창 두 개 복원');

    // 6. 클립보드 이력의 종류 탭(전체·텍스트·이미지·파일·즐겨찾기)
    await clip('clear');
    for(const text of ['ux clipboard alpha','ux clipboard beta']){await invoke('plugin:clipboard-manager|write_text',{text});await clip('capture');}
    await invoke('copy_files',{locations:[{rootId:root.id,path:'다 문서.txt'}],cut:false});await clip('capture');
    document.querySelector('[aria-label="도구 열기"]').click();
    const tab=await until(()=>[...document.querySelectorAll('.tools-tabs [role="tab"]')].find(item=>item.textContent==='클립보드'),'도구 탭');tab.click();
    await until(()=>document.querySelectorAll('.clipboard-list [role="option"]').length===3,'클립보드 목록');
    const count=id=>document.querySelector(`.clipboard-types [data-type="${id}"] .clipboard-count`)?.textContent;
    verify('종류 탭에 전체·텍스트·이미지·파일 개수 표시',count('all')==='3'&&count('text')==='2'&&count('image')==='0'&&count('files')==='1');
    document.querySelector('.clipboard-types [data-type="text"]').click();
    await until(()=>document.querySelectorAll('.clipboard-list [role="option"]').length===2,'텍스트 탭');
    verify('텍스트 탭은 텍스트 이력만 표시',[...document.querySelectorAll('.clipboard-list [role="option"]')].every(item=>item.dataset.kind==='text'));
    const history=document.querySelector('.clipboard-history');
    key(history,'4',{ctrlKey:true,metaKey:true});await until(()=>document.querySelectorAll('.clipboard-list [role="option"]').length===1,'파일 탭 단축키');
    verify('Ctrl/⌘+4로 파일 이력만 표시',document.querySelector('.clipboard-list [role="option"]').dataset.kind==='files');
    key(history,'3',{ctrlKey:true,metaKey:true});await until(()=>document.querySelector('.clipboard-list .empty-state'),'이미지 탭');
    verify('비어 있는 종류는 안내 문구 표시',document.querySelector('.clipboard-list .empty-state').textContent.includes('이미지'));
    key(history,'1',{ctrlKey:true,metaKey:true});await until(()=>document.querySelectorAll('.clipboard-list [role="option"]').length===3,'전체 탭');
    verify('클립보드 목록은 여러 항목이 한 번에 보이는 높이',document.querySelector('.clipboard-list').clientHeight>=46*5);
    [...document.querySelectorAll('.clipboard-actions button')].find(item=>item.textContent==='즐겨찾기').click();
    await until(()=>count('favorite')==='1','즐겨찾기 개수');
    verify('즐겨찾기 탭 개수 갱신',true);
    document.querySelector('dialog[open] [aria-label="닫기"]').click();await pause();

    // 8. 파일을 창 밖으로 끌면 운영체제 드래그로 넘긴다. 실제 OS 드래그는 마우스 단추가 눌린 상태에서만 시작한다.
    await ready();
    const dragged=rows(1).find(item=>nameOf(item))??rows(1)[0];const box=dragged.getBoundingClientRect();
    let handed;const watch=event=>{if(event.detail.phase==='native')handed=event.detail;};window.addEventListener('ed-file-drag',watch);
    const at=(x)=>({bubbles:true,cancelable:true,buttons:1,pointerId:31,clientX:x,clientY:box.top+box.height/2});
    dragged.dispatchEvent(new PointerEvent('pointerdown',{...at(box.left+30),button:0}));
    window.dispatchEvent(new PointerEvent('pointermove',at(box.left+80)));
    const ghost=!!document.querySelector('.file-drag-ghost');
    window.dispatchEvent(new PointerEvent('pointermove',at(-30)));
    window.dispatchEvent(new PointerEvent('pointerup',{...at(-30),buttons:0,button:0}));
    window.removeEventListener('ed-file-drag',watch);await pause();
    verify('창 안에서 끄는 동안은 앱 내부 끌기 표시',ghost);
    verify('창 밖으로 나가면 운영체제 드래그로 넘기고 앱 내부 끌기를 끝냄',handed?.entries?.length===1&&!document.querySelector('.file-drag-ghost')&&!document.querySelector('dialog[open]'));
    let refused=false;try{await invoke('drag_files',{locations:[{rootId:root.id,path:'../밖'}]});}catch{refused=true;}
    verify('연결 폴더 밖 경로는 운영체제 드래그 거부',refused);
    await invoke('drag_files',{locations:[{rootId:root.id,path:'다 문서.txt'}]});
    verify('단추를 누르지 않은 끌기 요청은 아무 곳에도 놓지 않고 끝남',!document.querySelector('dialog[open]'));

    // 7. 빠른 검색의 클립보드 보기는 창을 키우고, 파일 검색으로 돌아오면 원래 크기로 줄인다.
    const size=async()=>{const value=await invoke('plugin:window|inner_size',{label:'quick-search'});const scale=await invoke('plugin:window|scale_factor',{label:'quick-search'});return {width:value.width/scale,height:value.height/scale};};
    await invoke('quick_control',{action:'restore',location:null});await pause(300);const small=await size();
    await invoke('quick_control',{action:'expand',location:null});await pause(300);const large=await size();
    report.quickSizes={small,large};
    // 작은 화면에서는 두 크기 모두 작업 영역에 맞춰 줄어들므로 너비 차이로 확대를 확인한다.
    verify('클립보드 보기용 빠른 검색 창은 더 넓고 높게 확대',large.width>=small.width+100&&large.height>=small.height);
    verify('빠른 검색 기본 창은 결과를 넉넉히 보이는 크기',small.width>=Math.min(860,screen.availWidth-24)-2&&small.height>=Math.min(680,screen.availHeight-24)-2);
    await invoke('quick_control',{action:'restore',location:null});await pause(300);const restored=await size();
    verify('파일 검색으로 돌아오면 원래 크기로 복원',Math.abs(restored.width-small.width)<2&&Math.abs(restored.height-small.height)<2);
    await clip('clear');
    report.passed=true;
  }catch(error){report.errors.push(String(error));report.debug={active:(document.activeElement?.className||document.activeElement?.tagName)+' | '+(document.activeElement?.textContent||'').slice(0,40),selected:[...(pane(1)?.querySelectorAll('.file-row.selected')??[])].map(nameOf),dialog:!!document.querySelector('dialog[open]')};report.screen=document.body.innerText.slice(-1500);if(report.icons)report.icons=report.icons();}
  if(typeof report.icons==='function')delete report.icons;
  report.finished=new Date().toISOString();await invoke('ed_request',{kind:'smokeReport',payload:report});
})();
