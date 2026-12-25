(async()=>{
  const invoke=window.__TAURI_INTERNALS__.invoke,checkpoint='ed:explorer-checkpoint',previous=sessionStorage.getItem(checkpoint);
  const report=previous?JSON.parse(previous):{suite:'explorer',passed:false,tests:[],errors:[]};
  const until=async(check,label)=>{const end=Date.now()+15000;while(Date.now()<end){const value=await check();if(value)return value;await new Promise(r=>setTimeout(r,40));}throw new Error(`시간 초과: ${label}`);};
  const pause=()=>new Promise(r=>setTimeout(r,100));
  const verify=(name,value)=>{if(!value)throw new Error(name);report.tests.push({name,passed:true});};
  const set=(input,value)=>{Object.getOwnPropertyDescriptor(input instanceof HTMLSelectElement?HTMLSelectElement.prototype:input instanceof HTMLTextAreaElement?HTMLTextAreaElement.prototype:HTMLInputElement.prototype,'value').set.call(input,value);input.dispatchEvent(new Event(input instanceof HTMLSelectElement?'change':'input',{bubbles:true}));};
  const key=(target,key,props={})=>target.dispatchEvent(new KeyboardEvent('keydown',{key,bubbles:true,cancelable:true,...props}));
  const pane=n=>document.querySelectorAll('.explorer-pane')[n-1];
  const rows=()=>[...pane(1).querySelectorAll('.file-row')];
  const find=name=>rows().find(row=>row.title.split(/[\\/]/).pop()===name);
  const treeWidth=n=>pane(n).querySelector('.folder-tree').getBoundingClientRect().width;
  const close=()=>document.querySelector('dialog[open] [aria-label="닫기"]').click();
  try{
    await until(()=>pane(1)?.querySelector('.file-row'),'앱 초기화');
    const root=(await invoke('ed_request',{kind:'init',payload:{}}))[0];
    const view=pane(1).querySelector('[aria-label="탐색창 1 보기 종류"]');
    const sort=pane(1).querySelector('[aria-label="탐색창 1 정렬 기준"]');
    const group=pane(1).querySelector('[aria-label="탐색창 1 분류 기준"]');
    if(previous){
      verify('탭·WebView 재시작 후 창별 트리 너비 유지',Math.abs(treeWidth(1)-report.treeWidth)<2&&Math.abs(treeWidth(2)-165)<2);
      verify('보기·정렬·분류·칼럼 재시작 복원',view.value==='content'&&sort.value==='created'&&group.value==='type'&&JSON.parse(sessionStorage.getItem('ed:panes'))[0].columns.includes('created'));
      verify('제외 폴더 재시작 복원',root.excludedPaths?.includes('비공개'));
      const result=await invoke('ed_request',{kind:'search',payload:{query:'제외 검증',limit:1000}});verify('재시작 후 제외 파일 검색에 나타나지 않음',result.total===0);
      sessionStorage.removeItem(checkpoint);report.passed=true;
    }else{
      for(const n of [1,2])pane(n).querySelector('[aria-label="폴더 트리 표시"]').click();await until(()=>pane(1).querySelector('.folder-tree [role="treeitem"]'),'트리 표시');
      const handle=pane(1).querySelector('[aria-label="폴더 트리 너비 조절"]'),initial=treeWidth(1),rect=handle.getBoundingClientRect();
      handle.dispatchEvent(new PointerEvent('pointerdown',{button:0,buttons:1,pointerId:23,clientX:rect.left+2,bubbles:true,cancelable:true}));
      handle.dispatchEvent(new PointerEvent('pointermove',{pointerId:23,buttons:1,clientX:rect.left+62,bubbles:true}));
      handle.dispatchEvent(new PointerEvent('pointerup',{pointerId:23,button:0,bubbles:true}));await pause();
      verify('트리 드래그 너비 변경과 다른 창 독립',Math.abs(treeWidth(1)-initial-60)<2&&Math.abs(treeWidth(2)-165)<2);
      handle.focus();key(handle,'ArrowRight');await pause();verify('트리 경계선 키보드 조절',Math.abs(treeWidth(1)-initial-70)<2);
      const savedWidth=treeWidth(1);pane(1).querySelector('[role="tab"]').focus();key(document.activeElement,'t',{ctrlKey:true});await until(()=>pane(1).querySelectorAll('[role="tab"]').length===2,'새 탭');
      verify('새 탭에서 창의 트리 너비 유지',Math.abs(treeWidth(1)-savedWidth)<2);pane(1).querySelector('[role="tab"]').click();await pause();verify('이전 탭으로 돌아와도 트리 너비 유지',Math.abs(treeWidth(1)-savedWidth)<2);
      verify('Windows 형식의 보기 종류 여덟 개 제공',view.options.length===8);
      // 정렬 목록은 스크롤 막대가 없으므로 모든 기준이 한 번에 보여야 마우스로 고를 수 있다.
      verify('정렬 기준 목록이 잘리지 않고 모든 기준 표시',sort.size===sort.options.length&&sort.options.length>8);
      verify('폴더의 기본 유형 칼럼은 폴더로 표시',find('문서').querySelector('[data-column="extension"]').textContent==='폴더');
      for(const option of [...view.options]){set(view,option.value);await pause();verify(`${option.textContent} 보기 실제 적용`,pane(1).querySelector('.file-table').dataset.view===option.value&&rows().length>0);}
      set(view,'list');set(sort,'name');await pause();
      // 실제 행 순서: 폴더 먼저, 숫자는 자연 순서, 영문 이름이 한글 이름보다 앞(검색 결과·Windows 탐색기와 같은 순서)
      const files=()=>rows().map(row=>row.title.split(/[\\/]/).pop()).filter(name=>/\.(txt|pdf|png)$/.test(name));
      const ascending=['Notes 2.txt','Notes 10.txt','안내.pdf','업무 보고서.txt','이미지.png'];
      if(files().join('|')!==ascending.join('|'))throw new Error('이름 오름차순 순서: '+files().join(','));
      verify('이름 정렬: 폴더 먼저, 자연 순서(2 < 10), 영문이 한글보다 앞',rows()[0].title.split(/[\\/]/).pop()==='대상');
      pane(1).querySelector('[role="columnheader"][data-column="name"] button').click();await pause();
      if(files().join('|')!==[...ascending].reverse().join('|'))throw new Error('이름 내림차순 순서: '+files().join(','));
      verify('이름 내림차순은 정확히 반대 순서',true);
      pane(1).querySelector('[role="columnheader"][data-column="name"] button').click();await pause();
      set(view,'list');set(sort,'created');await pause();verify('만든 날짜 정렬 기준 제공',pane(1).querySelector('[data-column="name"]').getAttribute('aria-sort')==='none');
      pane(1).querySelector('[aria-label="탐색창 1 표시 항목"]').click();const picker=await until(()=>document.querySelector('.search-columns-picker'),'속성 칼럼 선택');
      for(const label of ['만든 날짜','액세스한 날짜','특성']){const row=[...picker.querySelectorAll('label')].find(row=>row.querySelector('strong')?.textContent===label);row.querySelector('input').click();await pause();}
      picker.querySelector('[aria-label="표시 항목 닫기"]').click();await pause();
      verify('탐색창의 생성·접근·특성 칼럼 추가', ['created','accessed','attributes'].every(id=>pane(1).querySelector(`[role="columnheader"][data-column="${id}"]`)));
      verify('파일 시스템 생성 날짜 실제 표시',find('업무 보고서.txt').querySelector('[data-column="created"]').textContent!=='—');
      verify('다른 탐색창의 칼럼 설정 독립',!pane(2).querySelector('[data-column="created"]'));
      const heading=pane(1).querySelector('.file-columns');heading.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:500,clientY:220}));await until(()=>document.querySelector('.column-menu-fields'),'헤더 속성 메뉴');
      verify('헤더 우클릭에서도 속성 칼럼 선택 가능',document.querySelector('.column-menu-fields').textContent.includes('만든 날짜'));key(document.activeElement,'Escape');await pause();
      set(group,'type');await until(()=>pane(1).querySelector('.file-group-heading'),'유형 그룹');verify('유형별 분류 헤더와 항목 수 표시',pane(1).querySelector('.file-group-heading').textContent.includes('개'));
      rows()[0].focus();key(document.activeElement,'a',{ctrlKey:true});await pause();verify('분류 헤더를 제외한 모든 파일만 전체 선택',pane(1).querySelectorAll('.file-row.selected').length===rows().length&&!pane(1).querySelector('.file-group-heading.selected'));
      // 분류 묶음: 폴더 묶음이 맨 앞, 묶음 안 항목 수 합계가 전체 항목 수와 같다. 전체 경로는 분류 기준에 없다.
      const headings=()=>[...pane(1).querySelectorAll('.file-group-heading')].map(item=>({label:item.querySelector('strong').textContent,count:Number(item.querySelector('span').textContent.replace(/\D/g,''))}));
      verify('유형 분류는 폴더 묶음을 맨 앞에 두고 모든 항목을 한 번씩 담음',headings()[0].label==='폴더'&&headings().reduce((sum,item)=>sum+item.count,0)===rows().length);
      set(group,'extension');await pause();verify('확장자 분류도 폴더를 미지정이 아닌 폴더 묶음으로 표시',headings()[0].label==='폴더'&&!headings().some(item=>item.label==='미지정'));
      verify('전체 경로는 분류 기준에서 제외',![...group.options].some(option=>option.value==='fullPath'));
      set(group,'name');await pause();verify('이름 분류는 숫자 0–9·영문 대문자·한글 초성 묶음',headings().some(item=>item.label==='N')&&headings().some(item=>/^[ㄱ-ㅎ]$/.test(item.label)));
      // 분류된 목록에서 End·Home은 화면 순서의 마지막·첫 항목으로 선택과 초점을 함께 옮긴다.
      set(group,'type');await pause();rows()[0].click();rows()[0].focus();
      key(document.activeElement,'End');await until(()=>document.activeElement===rows().at(-1)&&rows().at(-1).classList.contains('selected'),'분류 목록 End 초점');
      key(document.activeElement,'Home');await until(()=>document.activeElement===rows()[0]&&rows()[0].classList.contains('selected'),'분류 목록 Home 초점');
      verify('분류 목록에서 End·Home이 화면 순서로 선택과 초점 이동',true);
      set(group,'none');await pause();find('업무 보고서.txt').click();find('업무 보고서.txt').focus();key(document.activeElement,' ');
      const preview=await until(()=>document.querySelector('.preview-modal'),'Space 미리보기');await until(()=>preview.querySelector('pre'),'텍스트 미리보기');
      const bounds=preview.getBoundingClientRect();verify('Space 미리보기는 화면 높이 90% 이상과 넓은 폭 사용',bounds.height>=innerHeight*.9&&bounds.width>=Math.min(1200,innerWidth*.9));
      verify('미리보기 내용 영역 높이 확보',preview.querySelector('.preview-body').getBoundingClientRect().height>=innerHeight*.65);close();await pause();
      const nativeButton=pane(1).querySelector('[aria-label="기본 탐색기에서 열기"]');verify('현재 폴더를 기본 탐색기로 여는 진입점 제공',nativeButton&&!nativeButton.disabled&&nativeButton.title.includes('현재 폴더'));
      document.querySelector('[aria-label="폴더 관리"]')?.click();
      if(!document.querySelector('dialog[open]'))[...document.querySelectorAll('.sidebar-nav')].find(button=>button.textContent.includes('인덱스 관리')).click();
      const excludeButton=await until(()=>document.querySelector('[aria-label$="인덱스 제외 폴더 설정"]'),'인덱스 제외 메뉴');excludeButton.click();await until(()=>document.querySelector('[aria-label="제외 폴더 경로"]'),'제외 입력');
      set(document.querySelector('[aria-label="제외 폴더 경로"]'),'비공개');await pause();document.querySelector('.index-exclusions button[type="submit"]').click();
      await until(()=>!document.querySelector('.index-exclusions'),'제외 설정 저장');close();await pause();
      const result=await invoke('ed_request',{kind:'search',payload:{query:'제외 검증',limit:1000}});verify('제외 폴더는 검색 결과에서 제거',result.total===0);
      const top=await invoke('ed_request',{kind:'list',payload:{rootId:root.id,path:''}});verify('제외 폴더는 탐색에서 유지',top.some(entry=>entry.name==='비공개'));
      const contents=await invoke('ed_request',{kind:'list',payload:{rootId:root.id,path:'비공개/하위'}});verify('제외 폴더 안의 파일은 탐색 가능',contents.some(entry=>entry.name==='제외 검증.txt'));
      // 색인하지 않은 위치(이 PC): 연결 폴더 밖의 경로도 탐색창에서 열고 다룬다.
      set(group,'none');set(view,'list');await pause();
      const places=await invoke('ed_request',{kind:'places',payload:{}});
      verify('이 PC 위치에 홈과 드라이브·볼륨 제공',places.some(place=>place.id==='pc:home')&&places.some(place=>/^pc:([A-Z]:|\/)$/.test(place.id))&&places.every(place=>place.browse));
      verify('사이드바에 이 PC 위치 표시',document.querySelectorAll('.sidebar .place-folder').length===places.length);
      const plain=text=>text.replace(/^\\\\\?\\(UNC\\)?/,(_,unc)=>unc?'\\\\':'');
      const separator=plain(root.absolutePath).includes('\\')?'\\':'/';
      const outside=plain(root.absolutePath).split(separator).slice(0,-1).join(separator)+separator+'색인 밖 폴더';
      pane(1).querySelector('.breadcrumbs').dispatchEvent(new MouseEvent('dblclick',{bubbles:true}));
      let address=await until(()=>pane(1).querySelector('.address-form input'),'주소 입력');
      // 경로를 복사하러 다른 프로그램에 다녀와도 입력칸은 그대로 있고, 앱 안의 다른 곳을 누르면 닫힌다.
      const leave=async inside=>{document.hasFocus=()=>inside;address.focus();address.dispatchEvent(new FocusEvent('focusout',{bubbles:true}));await pause();delete document.hasFocus;return !!pane(1).querySelector('.address-form input');};
      verify('다른 프로그램에 다녀와도 주소 입력칸을 유지',await leave(false));
      verify('앱 안의 다른 곳을 누르면 주소 입력을 마침',!(await leave(true)));
      pane(1).querySelector('.breadcrumbs').dispatchEvent(new MouseEvent('dblclick',{bubbles:true}));
      address=await until(()=>pane(1).querySelector('.address-form input'),'주소 다시 입력');set(address,outside);await pause();pane(1).querySelector('.address-form').requestSubmit();
      let toastText='';const toastWatch=setInterval(()=>{const toast=document.querySelector('.toast');if(toast)toastText=toast.textContent;},50);
      try{await until(()=>find('바깥 파일.txt')&&find('하위'),'연결 폴더 밖 경로 열기');}catch(error){throw new Error(`${error.message} · 주소 ${outside} · 알림 ${toastText}`);}finally{clearInterval(toastWatch);}
      verify('색인하지 않은 경로도 주소 입력으로 열고 파일 표시',true);
      const unindexed=await invoke('ed_request',{kind:'search',payload:{query:'바깥 파일',limit:100}});verify('이 PC 위치는 검색 대상이 아님',unindexed.total===0);
      const savedPane=JSON.parse(sessionStorage.getItem('ed:panes'))[0],savedTab=savedPane.tabs.find(tab=>tab.id===savedPane.activeTab),placeLocation=savedTab.history[savedTab.cursor];
      verify('연결 폴더 밖 경로는 이 PC 위치로 열림',placeLocation.rootId.startsWith('pc:'));
      const outsideFile=find('바깥 파일.txt');outsideFile.click();outsideFile.focus();await pause();key(outsideFile,'F2');
      const placeName=await until(()=>pane(1).querySelector('.rename-field input'),'이 PC 이름 입력');set(placeName,'바깥 이름변경.txt');key(placeName,'Enter');
      await until(()=>find('바깥 이름변경.txt'),'이 PC 위치 이름 바꾸기');verify('이 PC 위치에서도 목록 안 이름 바꾸기',!find('바깥 파일.txt'));
      await invoke('ed_request',{kind:'operation',payload:{action:'copy',entries:[{rootId:placeLocation.rootId,path:placeLocation.path+'/바깥 이름변경.txt'}],destination:{rootId:root.id,path:''}}});
      verify('이 PC 위치의 파일을 연결 폴더로 복사',(await invoke('ed_request',{kind:'list',payload:{rootId:root.id,path:''}})).some(entry=>entry.name==='바깥 이름변경.txt'));
      const victim=find('바깥 이름변경.txt');victim.click();victim.focus();await pause();key(victim,'Delete');
      const confirm=await until(()=>document.querySelector('dialog[open] .button.danger'),'이 PC 삭제 확인');
      verify('이 PC 위치 삭제는 운영체제 휴지통으로 안내',document.querySelector('dialog[open]').textContent.includes('운영체제 휴지통'));
      confirm.click();await until(()=>!find('바깥 이름변경.txt'),'이 PC 위치 휴지통 이동');
      verify('이 PC 위치의 파일을 운영체제 휴지통으로 이동',!(await invoke('ed_request',{kind:'list',payload:placeLocation})).some(entry=>entry.name==='바깥 이름변경.txt'));
      let blocked=false;try{await invoke('ed_request',{kind:'operation',payload:{action:'trash',entries:[{rootId:'pc:home',path:''}]}});}catch{blocked=true;}
      verify('이 PC 위치 자체(홈·드라이브)는 지울 수 없음',blocked);
      pane(1).querySelector('[aria-label="뒤로"]').click();await until(()=>find('문서'),'연결 폴더로 돌아가기');
      set(view,'content');set(group,'type');await pause();report.treeWidth=treeWidth(1);sessionStorage.setItem(checkpoint,JSON.stringify(report));location.reload();return;
    }
  }catch(error){report.errors.push(String(error));report.screen=document.body.innerText.slice(-5000);sessionStorage.removeItem(checkpoint);}
  report.finished=new Date().toISOString();await invoke('ed_request',{kind:'smokeReport',payload:report});
})();
