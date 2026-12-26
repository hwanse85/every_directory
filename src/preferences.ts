import {useEffect,useState} from "react";
import {invoke,isTauri} from "@tauri-apps/api/core";
import {listen} from "@tauri-apps/api/event";
import {readPreference,savePreference} from "./storage";
import type {ExplorerView,FileEntry} from "./types";

// 빠른 검색 작업 메뉴에 더하는 사용자 동작(셸 없이 프로그램 + 인자 틀로 실행)
export interface UserAction {name:string;program:string;args:string[];}
export interface Preferences {
 showHidden:boolean;showTemporary:boolean;showRecycleBin:boolean;highlightMatches:boolean;fontScale:number;
 activePaneAccent:"blue"|"violet"|"orange"|"green";defaultExplorerView:ExplorerView;searchDelay:number;searchPageSize:number;quickFullPath:boolean;followSearchSelection:boolean;
 clipboardEnabled:boolean;clipboardDays:number;clipboardKeyword:string;clipboardText:boolean;clipboardImages:boolean;clipboardFiles:boolean;clipboardMaxMb:number;clipboardExcludedApps:string;
 learnRanking:boolean;
 userActions:UserAction[];
 contentSearch:boolean;quickApps:boolean;quickCalculator:boolean;updateCheck:boolean;
}
export const defaultPreferences:Preferences={showHidden:false,showTemporary:false,showRecycleBin:false,highlightMatches:true,fontScale:100,activePaneAccent:"blue",defaultExplorerView:"list",searchDelay:80,searchPageSize:1000,quickFullPath:true,followSearchSelection:false,clipboardEnabled:true,clipboardDays:10,clipboardKeyword:"clip",clipboardText:true,clipboardImages:true,clipboardFiles:true,clipboardMaxMb:16,clipboardExcludedApps:"1password.exe;bitwarden.exe;keepass.exe;keepassxc.exe",learnRanking:true,userActions:[],contentSearch:false,quickApps:false,quickCalculator:false,updateCheck:false};
// 설정 창과 설정 파일 미리보기에 함께 쓰는 설정 이름과 숫자 단위
export const preferenceLabels:Record<keyof Preferences,string>={
 showHidden:"숨김 파일 표시",showTemporary:"임시·잠금 파일 표시",showRecycleBin:"휴지통 항목 표시",highlightMatches:"검색어 매칭 강조",followSearchSelection:"검색 결과 선택 시 탐색창 따라가기",
 quickFullPath:"빠른 검색에서 경로도 검색",contentSearch:"본문 검색(content:)",quickApps:"빠른 검색에 앱 표시",quickCalculator:"빠른 검색 계산",learnRanking:"고른 항목을 순위에 반영",
 searchDelay:"검색 입력 대기",searchPageSize:"한 번에 불러올 검색 결과",userActions:"빠른 검색 사용자 동작",updateCheck:"시작할 때 새 버전 확인",
 fontScale:"파일 목록 글자 크기",activePaneAccent:"활성 탐색창 강조 색",defaultExplorerView:"새 탐색창 기본 보기",
 clipboardEnabled:"클립보드 이력 기록",clipboardDays:"클립보드 보관 기간",clipboardKeyword:"빠른 검색 클립보드 키워드",clipboardText:"텍스트 기록",clipboardImages:"이미지·화면 캡처 기록",clipboardFiles:"파일·폴더 기록",clipboardMaxMb:"항목당 최대 저장 크기",clipboardExcludedApps:"클립보드 기록 제외 앱",
};
export const preferenceUnits={fontScale:"%",searchDelay:" ms",searchPageSize:"개",clipboardDays:"일",clipboardMaxMb:" MB"};
export function normalizePreferences(input:unknown):Preferences{
 // 알려진 설정 항목만 남긴다(백엔드가 덧붙인 preferencesWarning 같은 값이 설정 비교를 흔들지 않게).
 const source=(input&&typeof input==="object"?input:{}) as Record<string,unknown>;
 const value={...defaultPreferences} as Preferences;
 for(const key of Object.keys(defaultPreferences) as (keyof Preferences)[])if(typeof source[key]===typeof defaultPreferences[key])Object.assign(value,{[key]:source[key]});
 const bounds={fontScale:[90,140],searchDelay:[40,500],searchPageSize:[100,1000],clipboardDays:[1,60],clipboardMaxMb:[1,64]};
 for(const [key,[min,max]]of Object.entries(bounds)){const k=key as keyof typeof bounds;value[k]=Math.max(min,Math.min(max,Math.round(Number(value[k]))||defaultPreferences[k]));}
 if(!/^[\p{L}\p{N}_-]{1,32}$/u.test(value.clipboardKeyword))value.clipboardKeyword="clip";
 if(!["blue","violet","orange","green"].includes(value.activePaneAccent))value.activePaneAccent="blue";
 if(!["list","grid","compact","content","icons-small","icons-medium","icons-large","icons-extra"].includes(value.defaultExplorerView))value.defaultExplorerView="list";
 value.userActions=(Array.isArray(source.userActions)?source.userActions:[]).filter((a):a is UserAction=>!!a&&typeof a==="object"&&typeof (a as UserAction).name==="string"&&typeof (a as UserAction).program==="string").slice(0,20).map(a=>({name:a.name,program:a.program,args:Array.isArray(a.args)?a.args.filter((x):x is string=>typeof x==="string").slice(0,20):[]}));
 return value;
}
let cached=normalizePreferences(readPreference("preferences",defaultPreferences));
let loaded:Promise<Preferences>|undefined;
const subscribers=new Set<(p:Preferences)=>void>();
function publish(p:Preferences){cached=p;savePreference("preferences",p);document.documentElement.style.setProperty("--user-font-scale",String(p.fontScale/100));document.documentElement.dataset.paneAccent=p.activePaneAccent;subscribers.forEach(fn=>fn(p));}
let bridge:Promise<()=>void>|undefined;
let warning="";
export function loadPreferences():Promise<Preferences>{
 if(isTauri()&&!bridge)bridge=listen<Preferences>("ed-preferences",e=>publish(normalizePreferences(e.payload)));
 if(!loaded)loaded=(isTauri()?invoke<Preferences&{preferencesWarning?:string}>("preferences_control",{next:null}):Promise.resolve(cached)).then(p=>{warning=(p as Preferences&{preferencesWarning?:string}).preferencesWarning??"";publish(normalizePreferences(p));return cached;}).catch(error=>{loaded=undefined;throw error;});
 return loaded.then(()=>cached);
}
// 연달아 바꾼 설정은 차례로 저장한다. 겹쳐 보내면 먼저 고른 값이 나중에 저장될 수 있다.
let saving:Promise<unknown>=Promise.resolve();
export function updatePreferences(p:Preferences):Promise<Preferences>{
 const save=saving.then(()=>isTauri()?invoke<Preferences>("preferences_control",{next:p}):normalizePreferences(p)).then(next=>{warning="";publish(next);return next;});
 saving=save.catch(()=>undefined);
 return save;
}
export function usePreferences(){const [p,set]=useState(cached);const [error,setError]=useState("");useEffect(()=>{subscribers.add(set);let active=true;void loadPreferences().then(()=>{if(active)setError(warning);}).catch(e=>{if(active)setError(String(e));});return()=>{active=false;subscribers.delete(set);};},[]);return {preferences:p,preferencesError:error};}
import.meta.hot?.dispose(()=>{void bridge?.then(remove=>remove());});
export function temporaryFile(name:string){return /^(~\$|\.~lock\.|\.#)|\.(tmp|temp|swp|swo)$/i.test(name);}
export function recyclePath(path:string){return path.split(/[\\/]/).some(part=>["$recycle.bin","recycler",".trash",".trashes",".every-directory-trash"].includes(part.toLowerCase()));}
export function visibleFile(entry:FileEntry,p:Pick<Preferences,"showHidden"|"showTemporary"|"showRecycleBin">){
 if(recyclePath(entry.path))return p.showRecycleBin;
 if(temporaryFile(entry.name))return p.showTemporary;
 return p.showHidden||!(entry.hidden||entry.path.split(/[\\/]/).some(part=>part.startsWith('.')));
}
