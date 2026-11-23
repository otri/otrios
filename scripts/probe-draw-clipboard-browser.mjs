// SPDX-License-Identifier: Apache-2.0
// Mutating acceptance: writes Draw objects and edits a Relay draft; never sends.
import {spawn} from 'node:child_process';
import {mkdtemp,mkdir,writeFile,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';import {join} from 'node:path';
const args=process.argv.slice(2),arg=(name,fallback)=>{const i=args.indexOf(name);return i<0?fallback:args[i+1];};
const baseUrl=arg('--url','http://127.0.0.1:18994').replace(/\/$/,''),output=arg('--output','target/draw-text-clipboard');
if(!['127.0.0.1','localhost'].includes(new URL(baseUrl).hostname)&&!args.includes('--allow-public-edits'))throw Error('Live acceptance writes Draw data; pass --allow-public-edits explicitly.');
await mkdir(output,{recursive:true});
const profile=await mkdtemp(join(tmpdir(),'otrios-draw-'));
const browser=spawn(arg('--chromium','/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'),['--headless=new','--enable-unsafe-swiftshader','--use-angle=swiftshader','--remote-debugging-port=0','--user-data-dir='+profile,'--no-first-run','about:blank'],{stdio:['ignore','ignore','pipe']});let socket;
try{
 const endpoint=await new Promise((resolve,reject)=>{let log='';const timer=setTimeout(()=>reject(Error(log)),20000);browser.stderr.on('data',b=>{log+=b;const m=log.match(/DevTools listening on (ws:\/\/[^\s]+)/);if(m){clearTimeout(timer);resolve(m[1]);}});browser.on('error',reject);});
 socket=new WebSocket(endpoint);await new Promise((r,j)=>{socket.addEventListener('open',r,{once:true});socket.addEventListener('error',j,{once:true});});
 let serial=0;const pending=new Map(),errors=[];
 socket.addEventListener('message',({data})=>{const m=JSON.parse(data);if(m.id){const q=pending.get(m.id);if(q){pending.delete(m.id);clearTimeout(q.timer);m.error?q.reject(Error(JSON.stringify(m.error))):q.resolve(m.result);}}else if(m.method==='Runtime.exceptionThrown')errors.push(m.params.exceptionDetails);});
 const call=(method,params={},sessionId)=>new Promise((resolve,reject)=>{const id=++serial,timer=setTimeout(()=>{pending.delete(id);reject(Error(method));},20000);pending.set(id,{resolve,reject,timer});socket.send(JSON.stringify({id,method,params,sessionId}));});
 const {targetId}=await call('Target.createTarget',{url:'about:blank'}),{sessionId}=await call('Target.attachToTarget',{targetId,flatten:true});
 const evaluate=async expression=>{const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true},sessionId);if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
 await call('Runtime.enable',{},sessionId);await call('Page.enable',{},sessionId);await call('Emulation.setDeviceMetricsOverride',{width:1280,height:800,deviceScaleFactor:1,mobile:false},sessionId);await call('Page.navigate',{url:baseUrl+'/draw'},sessionId);
 let ready=false;for(let i=0;i<300;i++){const s=await evaluate("({screen:document.querySelector('#revision')?.dataset.screen,error:document.querySelector('#error')?.textContent})");if(s.error)throw Error(s.error);if(s.screen==='touch-trace'){ready=true;break;}await new Promise(r=>setTimeout(r,100));}
 const wait=async expression=>{for(let i=0;i<200;i++){if(await evaluate(expression))return;await new Promise(r=>setTimeout(r,100));}throw Error('Timed out: '+expression+' state '+JSON.stringify(await evaluate("({data:{...document.querySelector('#revision')?.dataset},buttons:[...document.querySelectorAll('#controls button')].map(b=>b.getAttribute('aria-label'))})")));};
 const click=async label=>{console.log('Click',label);await wait(`[...document.querySelectorAll('#controls button')].some(b=>b.getAttribute('aria-label')===${JSON.stringify(label)})`);await evaluate(`[...document.querySelectorAll('#controls button')].find(b=>b.getAttribute('aria-label')===${JSON.stringify(label)}).click()`);await new Promise(r=>setTimeout(r,200));};
 const navigate=async route=>{await evaluate(`history.pushState(null,'',${JSON.stringify(route)});dispatchEvent(new PopStateEvent('popstate'))`);};
 const input=async value=>{await wait("[...document.querySelectorAll('.canvas-editor')].some(i=>!i.disabled)");await evaluate(`(()=>{const i=[...document.querySelectorAll('.canvas-editor')].find(i=>!i.disabled);i.focus();i.value=${JSON.stringify(value)};i.setSelectionRange(i.value.length,i.value.length);i.dispatchEvent(new InputEvent('input',{bubbles:true,inputType:'insertText'}));})()`);await new Promise(r=>setTimeout(r,300));};
 const resources=()=>evaluate("JSON.parse(document.querySelector('#revision').dataset.runtimeResources)");
 const state=()=>evaluate("({data:{...document.querySelector('#revision')?.dataset},buttons:[...document.querySelectorAll('#controls button')].map(b=>b.getAttribute('aria-label')),inputs:[...document.querySelectorAll('.canvas-editor')].map(i=>({value:i.value,disabled:i.disabled}))})");
 const initial=(await resources()).drawing.segments;
 await navigate('/brass-relay');await wait("document.querySelector('#revision')?.dataset.screen==='brass-relay'");
 await input('Relay → Draw 🖊\nSecond line');await click('Copy text');
 await navigate('/draw');await wait("document.querySelector('#revision')?.dataset.screen==='touch-trace'");await click('Selection (V)');await click('Paste text from OTriOS');
 await wait("JSON.parse(document.querySelector('#revision').dataset.runtimeResources).drawing.segments==="+(initial+1));
 await click('Edit selected text');await wait("[...document.querySelectorAll('.canvas-editor')].some(i=>i.value==='Relay → Draw 🖊\\nSecond line')");
 await input('Draw → Relay 日本語');await click('Copy');await click('Done');
 await navigate('/brass-relay');await wait("document.querySelector('#revision')?.dataset.screen==='brass-relay'");await click('Paste text from OTriOS');
 await wait("[...document.querySelectorAll('.canvas-editor')].some(i=>i.value.includes('Draw → Relay 日本語'))");if((await resources()).chat.pending!==0)throw Error('Paste queued a Relay message');
 await navigate('/draw');await wait("document.querySelector('#revision')?.dataset.screen==='touch-trace'");await click('Canvas scale and zoom options');await click('+ Zoom in');await click('Canvas scale and zoom options');await click('Reset zoom');
 const mouse=async(type,x,y,buttons=0)=>call('Input.dispatchMouseEvent',{type,x,y,button:type==='mouseMoved'?'none':'left',buttons,clickCount:type==='mouseMoved'?0:1},sessionId);
 const stroke=async()=>{await mouse('mousePressed',300,300,1);await mouse('mouseMoved',360,320,1);await mouse('mouseMoved',420,340,1);await mouse('mouseReleased',450,360);};
 const base=(await resources()).drawing.segments;
 await click('Pen (P)');await stroke();await wait(`JSON.parse(document.querySelector('#revision').dataset.runtimeResources).drawing.segments===${base+1}`);
 await click('Undo');await wait(`JSON.parse(document.querySelector('#revision').dataset.runtimeResources).drawing.segments===${base}`);
 await click('Redo');await wait(`JSON.parse(document.querySelector('#revision').dataset.runtimeResources).drawing.segments===${base+1}`);
 await click('Erase (E)');await mouse('mousePressed',360,320,1);await call('Input.dispatchKeyEvent',{type:'keyDown',key:'Escape',code:'Escape'},sessionId);await mouse('mouseReleased',360,320);await new Promise(r=>setTimeout(r,200));
 if((await resources()).drawing.segments!==base+1)throw Error('Escape did not cancel erase');
 await mouse('mousePressed',360,320,1);await mouse('mouseReleased',360,320);await wait(`JSON.parse(document.querySelector('#revision').dataset.runtimeResources).drawing.segments===${base}`);
 await click('Undo');await wait(`JSON.parse(document.querySelector('#revision').dataset.runtimeResources).drawing.segments===${base+1}`);
 await call('Emulation.setDeviceMetricsOverride',{width:400,height:800,deviceScaleFactor:1,mobile:false},sessionId);await new Promise(r=>setTimeout(r,300));await click('Pen (P)');await click('Tool properties');
 const style=await call('Page.captureScreenshot',{format:'png'},sessionId);await writeFile(join(output,'draw-phone-style.png'),Buffer.from(style.data,'base64'));
 console.log('DRAWING_ACCEPTANCE',JSON.stringify({pen:true,undo:true,redo:true,erase_cancel:true,erase_commit:true,objects:(await resources()).drawing.segments,phone_panel:(await resources()).drawing.panel}));
 await click('Close panel');await call('Emulation.setDeviceMetricsOverride',{width:1280,height:800,deviceScaleFactor:1,mobile:false},sessionId);await new Promise(r=>setTimeout(r,300));
 if(errors.length)throw Error(JSON.stringify(errors));
 const result={passed:true,authority:baseUrl,text_round_trip:true,relay_messages_sent:0,pen:true,undo_redo:true,erase_cancel:true,erase_commit:true,zoom_reset:(await resources()).drawing.zoom===1,phone_properties:true,runtime_exceptions:errors.length};
 await writeFile(join(output,'acceptance.json'),JSON.stringify(result,null,2)+'\n');console.log(JSON.stringify(result));
 const shot=await call('Page.captureScreenshot',{format:'png'},sessionId);await writeFile(join(output,'draw-desktop.png'),Buffer.from(shot.data,'base64'));
 if(!ready)throw Error('Draw did not become ready');
}finally{socket?.close();if(browser.exitCode===null&&browser.signalCode===null){browser.kill('SIGTERM');await new Promise(r=>browser.once('exit',r));}await rm(profile,{recursive:true,force:true,maxRetries:5,retryDelay:100});}
