// SPDX-License-Identifier: Apache-2.0
// Presentation owner: monotonic clock, cached GPU geometry, input forwarding.
import init,{CanvasPresentation} from './pkg/otrios_dashboard.js';
import {SceneRenderer} from './gpu-scene.mjs';
import {DocumentLayers} from './document-transfer.mjs';
import {PresentationLayers} from './presentation-transfer.mjs';
import {AppTransfers} from './app-transfers.mjs';
import {TextInputs,TextClipboardWrites} from './text-input.mjs';
import {PointerSamples,sampleTime} from './touch-input.mjs';
import {layoutViewport,chatViewport,pointerPosition,semanticBounds,viewportRequestNeeded} from './viewport.mjs';
import {loadFontResource,loadEmojiResource} from './font-resource.mjs';
import {loadAppRelease} from './app-catalog.mjs';
import {connectSession,bridgeWorker} from './session.mjs';
const timingToolsReady=new URL(location.href).searchParams.get('timings')==='1'?import('./navigation-timings.mjs'):null;
let timingTools=null,timings=null;
const canvas=document.querySelector('#view'),controlsLayer=document.querySelector('#controls'),stageElement=document.querySelector('.screen');
const login=document.querySelector('#monitoring-login'),form=document.querySelector('#monitoring-form'),loginError=document.querySelector('#login-error');
let monitoringAuth={authenticated:false},modelAuthRequired=false;
function showAuth(){const needed=modelAuthRequired&&!monitoringAuth.authenticated;if(needed&&!login.open)login.showModal();else if(!needed&&login.open)login.close();document.querySelector('#login-submit').disabled=!!monitoringAuth.pending;document.querySelector('#login-submit').textContent=monitoringAuth.pending?'Signing in…':'Sign in';loginError.textContent=monitoringAuth.error||'';}
const connection=document.querySelector('#connection'),dot=document.querySelector('#connection-dot'),revision=document.querySelector('#revision'),error=document.querySelector('#error');
function fatal(e){error.hidden=false;error.textContent=String(e);connection.textContent='Unable to open this space';}
const initialRelease=new URL(import.meta.url).pathname.match(/^\/releases\/([a-f0-9]{64})\/web\//)?.[1]||null;
const screenFromPath=()=>location.pathname.replace(/\/$/,'')||'/';
const screenUrl=()=>screenFromPath()+location.search;
let followingHistory=true,requestedScreen=screenFromPath(),routedScreen=null,routedUi=null;
function restoreScreen(){followingHistory=true;requestedScreen=screenFromPath();return requestedScreen;}
function reflectScreen(screen,ready,ui,title){
  if(!ready||!screen)return;
  const url=`${screen}${location.search}`;
  if(followingHistory){
    if(requestedScreen&&screen!==requestedScreen)return;
    routedScreen=screen;followingHistory=false;history.replaceState(null,'',url);
  }else if(screen!==routedScreen){routedScreen=screen;history[ui===routedUi?'replaceState':'pushState'](null,'',url);}
  routedUi=ui;
  const name=screen==='/'?'OTriOS':title||'OTriOS';
  const pageTitle=name==='OTriOS'?'OTriOS':`OTriOS · ${name}`,meta=document.querySelector('meta[property="og:title"]');
  if(document.title!==pageTitle)document.title=pageTitle;
  if(meta.content!==name)meta.content=name;
}
// Start before Wasm initialization. An unopened app has no user edits to lose.
let offerRelease=r=>{if(initialRelease&&r.id!==initialRelease)location.replace(screenUrl());};
let session,transportBridge=null,observedRelease;
function startDiscovery(){if(session){session.resume();return;}session=connectSession({current:initialRelease,
  onRelease:r=>{observedRelease=r;offerRelease(r);},
  onState:(bytes,epoch)=>transportBridge?.receive('state',bytes,epoch),
  onInk:(bytes,epoch)=>transportBridge?.receive('ink',bytes,epoch),
  onChat:(bytes,epoch)=>transportBridge?.receive('chat',bytes,epoch),
  onCollection:(bytes,epoch)=>transportBridge?.receive('collection',bytes,epoch),
  onSpaces:(bytes,epoch)=>transportBridge?.receive('spaces',bytes,epoch),
  onStatus:(ready,epoch)=>transportBridge?.status(ready,epoch),
  onError:error=>console.warn('Session:',error),
});}
startDiscovery();
window.addEventListener('pagehide',()=>session.stop());
window.addEventListener('pageshow',e=>{if(e.persisted)startDiscovery();});
try{
  if(timingToolsReady){timingTools=await timingToolsReady;timings=timingTools.createTimingDiagnostics({location,performance,document,navigator});}
  if('serviceWorker' in navigator){
    revision.dataset.cacheState='starting';
    navigator.serviceWorker.addEventListener('controllerchange',()=>navigator.serviceWorker.controller?.postMessage({type:'artifact-cache-status'}));
    navigator.serviceWorker.addEventListener('message',({data})=>{if(data?.type==='artifact-cache-status'){revision.dataset.cacheState=data.enabled?'ready':'unavailable';if(data.enabled){revision.dataset.cacheBytes=String(data.bytes);revision.dataset.cacheLimit=String(data.limit);revision.dataset.cacheEntries=String(data.count);}}});
    navigator.serviceWorker.register(new URL('./artifact-cache-worker.js',import.meta.url),{type:'module',scope:'/'}).then(()=>navigator.serviceWorker.ready).then(reg=>reg.active?.postMessage({type:'artifact-cache-status'})).catch(e=>{revision.dataset.cacheState='unavailable';console.warn('Artifact cache unavailable',e);});
  }else revision.dataset.cacheState='unsupported';
  const [wasmModule,fontResource,appRelease,emojiResource]=await Promise.all([
    WebAssembly.compileStreaming(fetch(new URL('./pkg/otrios_dashboard_bg.wasm',import.meta.url))).then(module=>{timings?.mark('wasmCompiled');return module;}),
    loadFontResource(import.meta.url).then(font=>{timings?.mark('fontLoaded');return font;}),loadAppRelease(import.meta.url).then(release=>{timings?.mark('catalogAdmitted');return release;}),loadEmojiResource(import.meta.url),
  ]);
  await init({module_or_path:wasmModule});const presenter=new CanvasPresentation();presenter.set_emoji_resource(emojiResource.bytes);presenter.set_font(fontResource.bytes,fontResource.hash);timings?.mark('presenterReady');
  const worker=new Worker(new URL('./state-worker.js',import.meta.url),{type:'module'});
  let desiredViewport=layoutViewport(innerWidth,innerHeight);
  let storedAppearance;
  const clipboardWrites=new TextClipboardWrites(text=>navigator.clipboard.writeText(text),m=>command(m));
  let model=null,queue=[],busy=false,releaseCandidate=null,reloading=false,workerFailed=false;
  let keyboardFocus=true,mirroringFocus=false;
  const textInputs=new TextInputs(controlsLayer,m=>command(m),()=>keyboardFocus);
  function command(m,event,downAt){if(timings&&(['activate','navigate','back'].includes(m.type)||(m.type==='pointer'&&m.args[0]===2)))m.timing=timings.input(event,downAt);if(reloading)return;if(queue.length>=128){fatal('Input queue full. Please wait for state processing.');return;}const previous=queue.at(-1);if(['text-input','text-scroll','map-scroll'].includes(m.type)&&previous?.type===m.type&&previous.epoch===m.epoch&&previous.id===m.id){if(m.type==='map-scroll')m.delta+=previous.delta;if(m.type==='text-input')m.selectionOnly=!!m.selectionOnly&&!!previous.selectionOnly;queue[queue.length-1]=m;}else queue.push(m);pump();}
  function pump(){if(!busy&&model&&queue.length){busy=true;const message=queue.shift();timings?.dispatched(message.timing);worker.postMessage(message);}else if(!busy&&releaseCandidate&&(!model||!queue.length)&&!pointers.size&&!moves.size&&!textInputs.composing&&!reloading){reloading=true;worker.postMessage({type:'release-commit',entry:releaseCandidate});}}
  window.addEventListener('popstate',()=>command({type:'navigate',screen:restoreScreen()}));
  const gl=canvas.getContext('webgl',{alpha:false,antialias:false,depth:true,stencil:false});if(!gl)throw new Error('This dashboard requires WebGL.');
  const query=new URL(location.href).searchParams;
  let renderer,staticLayer,motionLayer,hudLayer,effectsLayer,modelLayer,worldLayer,documentLayers,presentationLayers,graphicsLost=false,graphicsGeneration=0;
  function createGraphics(){
    renderer=new SceneRenderer(gl,{stableTextQuads:query.get('stable-quads')==='1',atlasScale:query.has('font-probe')?0:2,linearLight:query.get('linear-light')==='1'||query.get('font-probe')==='1'});
    staticLayer=renderer.createLayer();motionLayer=renderer.createLayer();hudLayer=renderer.createLayer();effectsLayer=renderer.createLayer();modelLayer=renderer.createModelLayer();worldLayer=renderer.createWorldLayer();documentLayers=new DocumentLayers(renderer);presentationLayers=new PresentationLayers(renderer);
    renderer.setFont({curveWidth,curveHeight,curves:presenter.font_curves(),bandWidth,bandHeight,bands:presenter.font_bands(),emojiTileSize:64,emojiRaster:id=>presenter.font_emoji_raster(id)});
  }
  const [curveWidth,curveHeight,bandWidth,bandHeight]=presenter.font_dimensions();
  createGraphics();revision.dataset.fontRenderer='analytic-quadratic-cached';revision.dataset.gamma=renderer.linearLight?'linear-light-srgb':'authored-srgb';revision.dataset.alpha='premultiplied';
  let pendingFrameAck=null;
  let hudRevision=-1,dirty=true,lastFontCache='',fontProbed=false;const fontProbeRequested=['1','direct'].includes(query.get('font-probe'));const controls=new Map();
  function resize(){if(graphicsLost||gl.isContextLost())return;try{dirty=renderer.fitCanvas(canvas)||dirty;}catch(error){fatal(error);}}
  let layoutWidth=innerWidth,layoutHeight=innerHeight,baseViewport=desiredViewport,requestedViewportContext=null;
  function requestViewport(next){
    const context=JSON.stringify([model?.ui,model?.epoch,model?.viewportPolicy||{kind:'fit'}]);
    if(!viewportRequestNeeded(desiredViewport,next,requestedViewportContext,context))return;
    desiredViewport=next;requestedViewportContext=context;
    const preserveInput=model?.viewportPolicy?.kind==='responsive';
    if(!preserveInput){moves.clear();for(const id of pointers){if(canvas.hasPointerCapture(id))canvas.releasePointerCapture(id);}pointers.clear();pointerStarts.clear();}
    command({type:'viewport',size:next,layoutViewport:baseViewport,preserveInput});
  }
  const fitVisibleViewport=()=>{
    const v=window.visualViewport;if(v&&v.scale>1.01)return;
    const width=v?.width||innerWidth,height=v?.height||innerHeight;
    // A collapsed/rotating browser surface can briefly report no available area.
    if(![layoutWidth,layoutHeight,width,height].every(n=>Number.isFinite(n)&&n>0))return;
    document.documentElement.style.setProperty('--visible-height',`${height}px`);document.documentElement.style.setProperty('--visible-width',`${width}px`);document.documentElement.style.setProperty('--visible-top',`${v?.offsetTop||0}px`);document.documentElement.style.setProperty('--visible-left',`${v?.offsetLeft||0}px`);
    baseViewport=layoutViewport(layoutWidth,layoutHeight,model?.viewportPolicy||{kind:'fit'});
    if(model)requestViewport(model.presentation==='chat'?chatViewport(width,height):baseViewport);
    resize();
  };
  window.visualViewport?.addEventListener('resize',fitVisibleViewport);window.visualViewport?.addEventListener('scroll',fitVisibleViewport);fitVisibleViewport();
  resize();new ResizeObserver(resize).observe(canvas);window.addEventListener('resize',()=>{
    if(!document.activeElement?.matches('.canvas-editor')||innerWidth!==layoutWidth)layoutHeight=innerHeight;
    layoutWidth=innerWidth;fitVisibleViewport();
  });
  function accept(f){
    if(graphicsLost||gl.isContextLost()||f.graphicsGeneration!==graphicsGeneration){worker.postMessage({type:'frame-ack',serial:f.serial,documentToken:f.document?.token,presentationToken:f.uiChunks?.token});return;}
    if(['system','light','dark'].includes(f.appearance)){if(storedAppearance!==f.appearance){try{localStorage.setItem('otrios-appearance',f.appearance);}catch{}storedAppearance=f.appearance;}const resolved=f.appearanceDark?'dark':'light';if(document.documentElement.dataset.appearance!==resolved)document.documentElement.dataset.appearance=resolved;}
    const wasReflow=!!model?.reflow;if(model?.screen!==f.screen||model?.extent?.join('x')!==f.extent.join('x')){presenter.suspend();hudRevision=-1;scrollLabel='';}timings?.accept(f);
    if(model&&(model.ui!==f.ui||model.epoch!==f.epoch)){textInputs.clear();for(const b of controls.values())b.remove();controls.clear();}
    const wasChunked=presentationLayers.enabled;
    if(f.uiChunks)presentationLayers.accept(f.uiChunks);
    if(presentationLayers.enabled&&!wasChunked){staticLayer.setFrame({vertices:new Float32Array()});motionLayer.setFrame({vertices:new Float32Array()});}
    if(f.document){documentLayers.accept(f.document);revision.dataset.documentLoading=String(documentLayers.loading);revision.dataset.documentResources=String(documentLayers.layers.size);revision.dataset.documentGpu=JSON.stringify(documentLayers.stats());}
    model={...model,...f};if(presentationLayers.enabled){for(const key of ['vertices','glyphVertices','draws','textStyles','textPaints','textViews','overlayVertices','overlayGlyphVertices','overlayDraws','overlayStyles','overlayPaints','overlayViews'])delete model[key];}revision.dataset.motionViewport=JSON.stringify(f.motionViewport||null);revision.dataset.epoch=String(f.epoch);modelAuthRequired=!!f.authRequired;showAuth();stageElement.dataset.presentation=f.presentation;fitVisibleViewport();
    if(f.effects)effectsLayer.setFrame({vertices:f.effects});
    if(Object.hasOwn(f,"drawing"))worldLayer.setFrame(f.drawing,`${f.ui}:${f.epoch}`);
    if(Object.hasOwn(f,'model'))modelLayer.setFrame(f.model);
    if(f.reflow)model.reflow=!!f.reflow.length;
    if(!presentationLayers.enabled&&(f.vertices||(wasReflow&&!model.reflow)))staticLayer.setFrame(model);
    if(f.textPaints&&!model.reflow)staticLayer.setPaints(f.textPaints);
    if(f.textViews&&!model.reflow)staticLayer.setTextViews(f.textViews);
    if(f.overlayVertices)motionLayer.setFrame({vertices:f.overlayVertices,glyphVertices:f.overlayGlyphVertices,draws:f.overlayDraws,textStyles:f.overlayStyles});
    if(f.overlayPaints)motionLayer.setPaints(f.overlayPaints);
    if(f.overlayViews)motionLayer.setTextViews(f.overlayViews);
    if(f.controls){
      renderer.setLogicalSize(...f.extent);stageElement.style.setProperty('--aspect',String(f.extent[0]/f.extent[1]));
      canvas.dataset.logicalSize=f.extent.join('x');resize();
      presenter.set_reflow(f.reflow||new Uint8Array(),performance.now());

      const ids=new Set(f.controls.map(c=>c.id));for(const [id,b] of controls)if(!ids.has(id)){b.remove();controls.delete(id);}
      for(const c of f.controls){let b=controls.get(c.id);if(!b){b=document.createElement('button');b.type='button';b.dataset.sceneNode=String(c.id);b.addEventListener('focus',()=>{if(!mirroringFocus)command({type:'focus-control',epoch:Number(b.dataset.epoch),viewportRevision:model.viewportRevision,id:c.id,visible:keyboardFocus});});b.addEventListener('click',event=>command({type:'activate',epoch:Number(b.dataset.epoch),viewportRevision:model.viewportRevision,id:c.id},event));b.addEventListener('keydown',event=>{const arrow=event.key.startsWith('Arrow'),space=event.code==='Space'||event.key===' ',traverse=arrow&&b.dataset.draggable!=='true'&&model?.focus?.modal;if(event.key==='Enter'||space||(arrow&&b.dataset.draggable==='true')||traverse){event.preventDefault();event.stopPropagation();command({epoch:Number(b.dataset.epoch),viewportRevision:model.viewportRevision,...(traverse?{type:'focus-next',backward:['ArrowUp','ArrowLeft'].includes(event.key)}:{type:'focus-key',key:space?'Space':event.key})},event);}});controlsLayer.append(b);controls.set(c.id,b);}
        b.dataset.epoch=String(f.epoch);b.dataset.draggable=String(c.draggable);if(Number.isFinite(c.value)){b.setAttribute('aria-valuemin','0');b.setAttribute('aria-valuemax','100');b.setAttribute('aria-valuenow',String(c.value));}else{for(const name of ['aria-valuemin','aria-valuemax','aria-valuenow'])b.removeAttribute(name);}b.setAttribute('aria-label',c.label);b.disabled=c.disabled;b.setAttribute('role',c.role);if(c.role==='switch'||c.role==='checkbox')b.setAttribute('aria-checked',String(c.checked));else b.removeAttribute('aria-checked');if(c.toggle)b.setAttribute('aria-pressed',String(c.checked));else b.removeAttribute('aria-pressed');Object.assign(b.style,semanticBounds(c.bounds,f.extent));}
      const inputIds=new Set((f.inputs||[]).map(d=>d.id));for(const [id,b]of controls){b.tabIndex=inputIds.has(id)?-1:0;if(inputIds.has(id))b.setAttribute('aria-hidden','true');else b.removeAttribute('aria-hidden');}
      textInputs.accept(f);
      canvas.setAttribute('aria-label',f.text);revision.textContent=`VIEW ${f.snapshot.slice(0,12)}`;revision.dataset.snapshot=f.snapshot;revision.dataset.layout=f.layout;
    }
    // The responder system selects focus and the modal scope. The DOM only
    // projects that state; stable frames must not reclaim external dialog focus.
    if(f.focus){
      if(f.focus.modal){controlsLayer.setAttribute('role','dialog');controlsLayer.setAttribute('aria-modal','true');controlsLayer.setAttribute('aria-label',model.resources?.chat?.modal?'The Brass Relay dialog':'Settings');}
      else{controlsLayer.removeAttribute('role');controlsLayer.removeAttribute('aria-modal');controlsLayer.removeAttribute('aria-label');}
      if(!login.open&&!document.querySelector('dialog[open]')&&!graphicsLost){
        const active=document.activeElement,target=f.focus.id===null?(active===canvas||controlsLayer.contains(active)?canvas:null):controls.get(f.focus.id);
        mirroringFocus=true;
        try{textInputs.mirrorFocus(model,target);}finally{mirroringFocus=false;}
      }
      revision.dataset.focus=JSON.stringify(f.focus);
    }
    if(f.resources)revision.dataset.runtimeResources=JSON.stringify(f.resources);
    revision.dataset.screen=f.screen;revision.dataset.ui=f.ui||'';revision.dataset.state=f.state||'';revision.dataset.reordering=String(!!model.controls?.some(c=>c.draggable)&&!!model.reflow);dirty=true;
    if(f.resources?.chat)revision.dataset.chat=JSON.stringify(f.resources.chat);else delete revision.dataset.chat;
    if(f.resources?.map_scroll)revision.dataset.mapScroll=JSON.stringify(f.resources.map_scroll);else delete revision.dataset.mapScroll;
    if(f.resources?.text_scroll||f.resources?.text_document)revision.dataset.textScroll=JSON.stringify(f.resources.text_scroll||f.resources.text_document);else{delete revision.dataset.textScroll;scrollLabel='';scrollSamples=[];scrollLast=null;}
    reflectScreen(f.path,!!f.ui||f.authRequired,f.authRequired?f.path:f.ui,model.title);
    pump();pendingFrameAck={type:'frame-ack',serial:f.serial,documentToken:f.document?.token,presentationToken:f.uiChunks?.token};
  }
  transportBridge=bridgeWorker(session,(message,transfer=[])=>{if(timings&&message.type==='state-frame')message.receivedAt=timingTools.timestamp(performance);worker.postMessage(message,transfer);});
  const transferInput=document.createElement('input');transferInput.type='file';transferInput.hidden=true;transferInput.id='app-transfer-file';document.body.append(transferInput);
  const transfers=new AppTransfers({origin:location.origin,
    chooseFile:(kind,signal)=>new Promise(resolve=>{
      transferInput.value='';transferInput.accept=kind==='app'?'.otapp.zip,application/vnd.otrios.app+zip':'.otdata,application/vnd.otrios.app-data+zip';transferInput.setAttribute('aria-label',kind==='app'?'Choose app payload':'Choose data payload');
      const done=file=>{transferInput.removeEventListener('change',changed);transferInput.removeEventListener('cancel',cancelled);signal.removeEventListener('abort',cancelled);transferInput.value='';resolve(file);};
      const changed=()=>done(transferInput.files?.[0]||null),cancelled=()=>done(null);
      transferInput.addEventListener('change',changed,{once:true});transferInput.addEventListener('cancel',cancelled,{once:true});signal.addEventListener('abort',cancelled,{once:true});transferInput.click();
    }),
    download:(blob,name)=>{if(reloading)return;const url=URL.createObjectURL(blob),link=document.createElement('a');link.href=url;link.download=name;document.body.append(link);link.click();link.remove();setTimeout(()=>URL.revokeObjectURL(url),1000);},
    copy:text=>navigator.clipboard.writeText(text),reply:(id,reply)=>worker.postMessage({type:'transfer-reply',id,reply})});
  window.addEventListener('pagehide',()=>transfers.reset());
  stageElement.addEventListener('dragover',event=>{if(model?.transferDrop&&!reloading){event.preventDefault();event.dataTransfer.dropEffect='copy';}});
  stageElement.addEventListener('drop',event=>{if(!model?.transferDrop||reloading)return;event.preventDefault();const file=event.dataTransfer.files?.[0];if(file)command({type:'transfer-file-drop',epoch:model.epoch,file});else if(model.transferDrop==='app'){const text=event.dataTransfer.getData('text/uri-list')||event.dataTransfer.getData('text/plain');if(text)command({type:'transfer-url-drop',epoch:model.epoch,url:text.trim()});}});
  const attachment=document.createElement('input');attachment.id='chat-attachment';attachment.type='file';attachment.hidden=true;attachment.setAttribute('aria-label','Choose attachment to send');document.body.append(attachment);let attachmentEpoch=0;
  attachment.addEventListener('change',async()=>{const file=attachment.files?.[0],epoch=attachmentEpoch;attachment.value='';if(!file||reloading||model?.epoch!==epoch)return;if(file.size===0||file.size>256*1024){connection.textContent='Choose a non-empty attachment up to 256 KB.';return;}try{const name=file.name.replace(/[^A-Za-z0-9 _.-]/g,'_').replace(/^\.+/,'').slice(0,96)||'attachment.bin',bytes=new Uint8Array(await file.arrayBuffer());if(!reloading&&model?.epoch===epoch)command({type:'chat-attachment',epoch,name,bytes});}catch(error){connection.textContent=String(error);}});
  worker.onmessage=event=>{try{const m=event.data;if(m.type==='clipboard-write'){clipboardWrites.submit(m);return;}if(m.type==='transfer-task'){transfers.run(m.task,m.file);return;}if(m.type==='transfer-reset'){transfers.reset();return;}if(m.type==='chat-log'){const log=document.querySelector('#chat-log'),wanted=new Set(m.messages.map(v=>String(v.sequence)));for(const old of [...log.children])if(!wanted.has(old.dataset.sequence))old.remove();for(const message of m.messages){let row=[...log.children].find(n=>n.dataset.sequence===String(message.sequence));if(!row){row=document.createElement('p');row.dataset.sequence=String(message.sequence);const next=[...log.children].find(n=>Number(n.dataset.sequence)>message.sequence);log.insertBefore(row,next||null);}const attachments=(message.assets||[]).map(asset=>'[Attachment: '+asset.name+' ('+asset.bytes+' bytes)]').join('\n'),value=message.sender.name+': '+message.text+(attachments?'\n'+attachments:'');if(row.textContent!==value)row.textContent=value;}return;}if(m.type==='chat-identity'){fetch('/chat/identity',{method:'POST',credentials:'same-origin',headers:{'x-otrios-request':'session'}}).then(async response=>{if(!response.ok)throw Error('Guest identity is temporarily unavailable');const profile=await response.json();try{localStorage.setItem('otrios-chat-participant',JSON.stringify(profile));}catch{}session.reconnect();worker.postMessage({type:'chat-identity-ready'});}).catch(error=>{worker.postMessage({type:'chat-identity-ready'});connection.textContent=String(error);});return;}if(m.type==='state-send'&&m.timing)timings?.sent(m.timing);if(transportBridge.handle(m))return;switch(m.type){case 'choose-chat-file':if(!reloading&&model?.epoch===m.epoch){attachmentEpoch=m.epoch;attachment.value='';attachment.click();}break;case 'chat-download':if(!reloading&&model?.epoch===m.epoch&&m.bytes.length<=256*1024){const url=URL.createObjectURL(new Blob([m.bytes],{type:'application/octet-stream'})),link=document.createElement('a');link.href=url;link.download=m.name;document.body.append(link);link.click();link.remove();setTimeout(()=>URL.revokeObjectURL(url),1000);}break;case 'space-switch':{if(!/^[a-f0-9]{32}$/.test(m.space))throw Error('Invalid Space selection');const next=new URL('/',location.href);next.searchParams.set('space',m.space);history.replaceState(null,'',next);session.selectSpace(m.space);break;}case 'clear-private':clipboardWrites.clear();document.querySelector('#chat-log')?.replaceChildren();textInputs.clear();documentLayers.clear();presentationLayers.clear();revision.dataset.documentGpu=JSON.stringify(documentLayers.stats());presenter.set_reflow(new Uint8Array(),performance.now());model={epoch:model?.epoch,extent:model?.extent||[1280,800],reflow:false,presentation:'none',intent:[],ui:'',state:'',editing:false,screen:''};if(!graphicsLost&&!gl.isContextLost()){staticLayer.setFrame({vertices:new Float32Array()});motionLayer.setFrame({vertices:new Float32Array()});hudLayer.setFrame({vertices:new Float32Array()});effectsLayer.setFrame({vertices:new Float32Array()});modelLayer.setFrame(null);worldLayer.setFrame(null,'');}else{staticLayer.dispose();motionLayer.dispose();hudLayer.dispose();effectsLayer.dispose();modelLayer.dispose();worldLayer.dispose();}controlsLayer.replaceChildren();controls.clear();canvas.setAttribute('aria-label','Opening app');revision.dataset.ui='';revision.dataset.state='';dirty=true;break;case 'frame':accept(m);break;case 'command-ack':busy=false;pump();break;case 'release-candidate':releaseCandidate=m.entry;pump();break;case 'release-retry':if(releaseCandidate===m.entry)releaseCandidate=null;reloading=false;pump();break;case 'release':location.replace(screenUrl());break;case 'release-id':revision.dataset.release=m.id;session.setRelease(m.id);if(m.uiOnly){revision.dataset.uiUpdates=String(Number(revision.dataset.uiUpdates||0)+1);}break;case 'monitoring-auth':monitoringAuth=m;if(m.authenticated)form.elements.password.value='';showAuth();break;case 'online':dot.classList.toggle('online',m.online);connection.textContent=m.online?'Live shared space':'Offline · reconnect to confirm current state';break;case 'warning':connection.textContent=m.message;break;case 'error':fatal(m.message);break;}}catch(error){fatal(error);}};
  worker.onerror=e=>{workerFailed=true;fatal(e.message);session.reconnect();if(observedRelease)offerRelease(observedRelease);};
  offerRelease=r=>{if(initialRelease&&r.id!==initialRelease&&(workerFailed||!model?.ui)){location.replace(screenUrl());return;}worker.postMessage({type:'release-discovered',release:r});};
  if(observedRelease)offerRelease(observedRelease);
  form.addEventListener('submit',event=>{event.preventDefault();const data=new FormData(form);command({type:'login',username:String(data.get('username')),password:String(data.get('password'))});});
  function leaveLogin(){command({type:'navigate',screen:null});}
  document.querySelector('#login-back').addEventListener('click',leaveLogin);login.addEventListener('cancel',event=>{event.preventDefault();leaveLogin();});
  try{sessionStorage.removeItem('otrios-dashboard-v1');sessionStorage.removeItem('otrios-dashboard-presentation-v1');}catch{}
  let appearance='system';try{const saved=localStorage.getItem('otrios-appearance');if(['system','light','dark'].includes(saved))appearance=saved;}catch{}
  const systemAppearance=matchMedia('(prefers-color-scheme: dark)');
  systemAppearance.addEventListener('change',()=>worker.postMessage({type:'appearance',preference:model?.appearance||appearance,systemDark:systemAppearance.matches}));
  const start={type:'start',appearance,systemDark:systemAppearance.matches,clipboard:!!navigator.clipboard,space:new URL(location.href).searchParams.get('space'),reducedMotion:matchMedia('(prefers-reduced-motion: reduce)').matches,timings:!!timings,wasmModule,fontBytes:fontResource.bytes,fontHash:fontResource.hash,catalogBytes:appRelease.catalog,manifest:appRelease.manifest,moduleUrl:import.meta.url,viewport:desiredViewport,layoutViewport:baseViewport,release:initialRelease,screen:restoreScreen()};
  try{worker.postMessage(start);}catch(error){
    // Older engines may instantiate Wasm but reject cloning compiled modules.
    if(error.name!=='DataCloneError')throw error;
    delete start.wasmModule;worker.postMessage(start);
  }
  matchMedia('(prefers-reduced-motion: reduce)').addEventListener('change',event=>worker.postMessage({type:'reduced-motion',reduced:event.matches}));
  const pointers=new Set(),moves=new PointerSamples(),pointerStarts=new Map();
  const touchPointers=new Set();const cameraPointers=new Map();let spacePan=false,gestureScale=null,cursor=null;
  const drawingActive=()=>model?.presentation==='shared-ink';
  function drawingPosition(event){const rect=canvas.getBoundingClientRect();return pointerPosition(event.clientX,event.clientY,rect,model.extent);}
  function cameraCommand(data,capture){command({type:'drawing-camera',epoch:capture?.epoch??model?.epoch,viewportRevision:capture?.viewportRevision??model?.viewportRevision,...data});}
  for(const type of ['touchstart','touchmove'])canvas.addEventListener(type,event=>{if(drawingActive()&&event.cancelable)event.preventDefault();},{passive:false});
  canvas.addEventListener('contextmenu',event=>{if(drawingActive())event.preventDefault();});
  window.addEventListener('keydown',event=>{if(drawingActive()&&event.code==='Space'&&(event.target===canvas||event.target===document.body||event.target.getAttribute?.('aria-label')==='Drawing surface')){spacePan=true;event.preventDefault();event.stopImmediatePropagation();}},{capture:true});
  window.addEventListener('keyup',event=>{if(event.code==='Space')spacePan=false;},{capture:true});
  canvas.addEventListener('gesturestart',event=>{if(!drawingActive())return;event.preventDefault();gestureScale=touchPointers.size?null:event.scale||1;},{passive:false});
  canvas.addEventListener('gesturechange',event=>{if(!drawingActive())return;event.preventDefault();if(touchPointers.size||gestureScale===null)return;const scale=event.scale;if(!Number.isFinite(scale)||scale<=0)return;const point=Number.isFinite(event.clientX)?drawingPosition(event):cursor||model.extent.map(n=>n/2);cameraCommand({factor:scale/gestureScale,position:point});gestureScale=scale;},{passive:false});
  canvas.addEventListener('gestureend',event=>{if(drawingActive())event.preventDefault();gestureScale=null;},{passive:false});
  function flushMoves(){let batch;while((batch=moves.takeOrdered()))command(batch);}


  function pointer(e,phase){const p=pointerPosition(e.clientX,e.clientY,canvas.getBoundingClientRect(),model?.extent||[1280,800]);return {type:'pointer',epoch:model?.epoch,viewportRevision:model?.viewportRevision,args:[phase,e.pointerId,...p,sampleTime(e,performance),e.pressure,e.pointerType==='pen']};}
  window.addEventListener('pointerdown',()=>{keyboardFocus=false;},{capture:true});
  window.addEventListener('keydown',e=>{
    keyboardFocus=true;
    if(graphicsLost||e.isComposing||!model?.ui||e.target.closest?.('dialog,input,textarea,[contenteditable="true"]'))return;
    if(e.key==='Tab'&&(e.target===document.body||e.target===canvas||controlsLayer.contains(e.target))){
      e.preventDefault();e.stopImmediatePropagation();
      command({type:'focus-next',epoch:model.epoch,viewportRevision:model.viewportRevision,backward:!!e.shiftKey},e);
    }
  },{capture:true});
  canvas.addEventListener('wheel',e=>{
    if(graphicsLost)return;
    if(drawingActive()){
      e.preventDefault();if(model.resources?.drawing?.panel){command({type:'drawing-panel-scroll',epoch:model.epoch,delta:e.deltaY});return;}const rect=canvas.getBoundingClientRect();const unit=e.deltaMode===1?32:e.deltaMode===2?rect.height:1;
      if(gestureScale!==null||touchPointers.size)return;
      if(e.ctrlKey||model.resources?.preferences?.drawing_scroll_zooms){cameraCommand({factor:Math.exp(-e.deltaY*unit*(e.ctrlKey ? 0.01 : 0.002)),position:drawingPosition(e)});}
      else{cameraCommand({delta:[-e.deltaX*unit*model.extent[0]/rect.width,-e.deltaY*unit*model.extent[1]/rect.height],active:cameraPointers.size>0});}
      return;
    }
    if(!(model?.resources?.map_scroll||model?.resources?.panel_scroll||model?.resources?.oib_preview_scroll))return;
    e.preventDefault();
    const rect=canvas.getBoundingClientRect();
    const unit=e.deltaMode===1?32:e.deltaMode===2?rect.height:1;
    const delta=e.deltaY*unit*(model.extent[1]/rect.height);
    const position=pointerPosition(e.clientX,e.clientY,rect,model.extent);
    if(Number.isFinite(delta))command({type:'map-scroll',epoch:model.epoch,viewportRevision:model.viewportRevision,delta,position,id:position.map(Math.round).join(',')});
  },{passive:false});
  canvas.addEventListener('pointerdown',e=>{if(graphicsLost)return;e.preventDefault();
    if(drawingActive()&&(e.button===2||e.button===1||spacePan)){
      canvas.focus({preventScroll:true});canvas.setPointerCapture(e.pointerId);const record={epoch:model.epoch,viewportRevision:model.viewportRevision,x:e.clientX,y:e.clientY};cameraPointers.set(e.pointerId,record);cameraCommand({delta:[0,0],active:true},record);return;
    }
flushMoves();if(e.pointerType==='touch'){touchPointers.add(e.pointerId);gestureScale=null;}if(!document.activeElement?.matches('.canvas-editor'))canvas.focus({preventScroll:true});pointers.add(e.pointerId);if(timings)pointerStarts.set(e.pointerId,timingTools.eventTimestamp(e,performance));canvas.setPointerCapture(e.pointerId);command(pointer(e,0));});
  canvas.addEventListener('pointermove',e=>{if(drawingActive())cursor=drawingPosition(e);const pan=cameraPointers.get(e.pointerId);if(pan){const rect=canvas.getBoundingClientRect();cameraCommand({delta:[(e.clientX-pan.x)*model.extent[0]/rect.width,(e.clientY-pan.y)*model.extent[1]/rect.height],active:true},pan);pan.x=e.clientX;pan.y=e.clientY;return;}if(pointers.has(e.pointerId))moves.add(e,s=>pointer(s,1));});
  function finish(e,phase){flushMoves();touchPointers.delete(e.pointerId);const pan=cameraPointers.get(e.pointerId);if(pan){cameraPointers.delete(e.pointerId);cameraCommand({delta:[0,0],active:false},pan);return;}if(!pointers.has(e.pointerId))return;command(pointer(e,phase),e,pointerStarts.get(e.pointerId));pointerStarts.delete(e.pointerId);pointers.delete(e.pointerId);}
  canvas.addEventListener('pointerup',e=>finish(e,2));canvas.addEventListener('pointercancel',e=>finish(e,3));canvas.addEventListener('lostpointercapture',e=>finish(e,3));
  window.addEventListener('blur',()=>{spacePan=false;gestureScale=null;cameraPointers.clear();touchPointers.clear();moves.clear();for(const id of pointers){command({type:'pointer',args:[3,id,0,0,performance.timeOrigin+performance.now()]});if(canvas.hasPointerCapture(id))canvas.releasePointerCapture(id);}pointers.clear();pointerStarts.clear();command({type:'cancel'});});
  window.addEventListener('keydown',e=>{if(graphicsLost||e.isComposing||e.target.closest?.('input,textarea,dialog,[contenteditable="true"]'))return;if(drawingActive()){const shortcut=e.ctrlKey||e.metaKey;let code=null;if(shortcut&&e.key.toLowerCase()==='z')code=e.shiftKey?16:15;else if(shortcut&&['+','='].includes(e.key))code=10;else if(shortcut&&e.key==='-')code=11;else if(e.shiftKey&&['Digit1','Digit2','Digit0'].includes(e.code))code={Digit1:12,Digit2:13,Digit0:14}[e.code];else if(!shortcut&&!e.altKey)code={h:0,v:1,p:2,t:3,e:4,'?':6,Delete:20,Backspace:20}[e.key];if(shortcut&&e.key.toLowerCase()==='a')code=18;if(shortcut&&e.key.toLowerCase()==='c'){e.preventDefault();command({type:'clipboard-copy',epoch:model.epoch});return;}if(code!==undefined&&code!==null){e.preventDefault();command({type:'drawing-action',epoch:model.epoch,code});return;}}if((model?.resources?.map_scroll||model?.resources?.panel_scroll)&&['ArrowUp','ArrowDown','PageUp','PageDown','Home','End'].includes(e.key)){e.preventDefault();const delta={ArrowUp:-64,ArrowDown:64,PageUp:-model.extent[1]*.8,PageDown:model.extent[1]*.8,Home:-1e6,End:1e6}[e.key];command({type:'map-scroll',epoch:model.epoch,viewportRevision:model.viewportRevision,delta});return;}if(e.key==='Escape'){e.preventDefault();command({type:'back'},e);return;}if(!model?.editing||e.target.closest?.('#controls button'))return;const shortcut=e.ctrlKey||e.metaKey,key=shortcut&&e.key.toLowerCase()==='a'?'SelectAll':e.key;if(['Backspace','ArrowLeft','ArrowRight','Tab','Enter','SelectAll'].includes(key)){e.preventDefault();command({type:'key',key,select:e.shiftKey});}else if(!shortcut&&!e.altKey&&e.key.length===1){e.preventDefault();command({type:'text',text:e.key});}});
  window.addEventListener('paste',e=>{if(graphicsLost)return;if(e.target.closest?.('input,textarea,dialog,[contenteditable="true"]'))return;if(drawingActive()||model?.editing){e.preventDefault();command({type:'clipboard-paste',epoch:model.epoch,text:e.clipboardData.getData('text/plain')});}});
  let lastMetric=0,scrollSamples=[],scrollLast=null,scrollLabel='',scrollHudAt=0,scrollWasActive=false,scrollHudExtent='';
  function textScrollHud(now,active){
    if(active){
      const dt=scrollLast===null?0:now-scrollLast;
      if(dt>0&&dt<500)scrollSamples.push([now,dt]);else scrollSamples=[];
      scrollLast=now;while(scrollSamples.length>240||scrollSamples[0]?.[0]<now-1000)scrollSamples.shift();
    }else{scrollLast=null;}
    if(now-scrollHudAt>=500||active!==scrollWasActive||!scrollLabel||scrollHudExtent!==model.extent.join(',')){
      const elapsed=scrollSamples.reduce((sum,p)=>sum+p[1],0);
      scrollLabel=documentLayers.loading?'Preparing document...':active?(elapsed?`${(scrollSamples.length*1000/elapsed).toFixed(1)} fps - retained text / momentum scroll`:'Measuring scroll frames...'):'Idle - drag in any direction; release to coast';
      const [w,h]=model.extent;
      hudLayer.setFrame({vertices:presenter.scroll_hud(scrollLabel,w,h),glyphVertices:presenter.scroll_hud_glyphs(),draws:presenter.scroll_hud_draws()});
      scrollHudAt=now;scrollWasActive=active;scrollHudExtent=model.extent.join(',');
      revision.dataset.scrollStats=JSON.stringify({label:scrollLabel,active,samples:scrollSamples.length});
    }
  }
  function frame(now){
    // Loss can precede delivery of webglcontextlost by one animation frame.
    if(gl.isContextLost()){requestAnimationFrame(frame);return;}
    try{
      if(!busy&&moves.size)command(moves.takeOrdered());
      if(releaseCandidate)pump();
      const animated=model&&model.presentation==='motion';
      const reflow=model?.reflow&&presenter.reflow_active(now);
      if(!graphicsLost&&model&&(dirty||animated||reflow)){
        if(model.reflow)staticLayer.setFrame({vertices:presenter.reflow_vertices(now),glyphVertices:presenter.reflow_glyphs(),draws:presenter.reflow_draws()});
        if(animated){const [playing,speed,count]=model.intent;presenter.set_motion_viewport(model.motionViewport||[]);motionLayer.setFrame({vertices:presenter.vertices(model.intent[3]!==0,playing!==0,speed,count,now,model.updates)});const bucket=Math.floor(now/1000);if(hudRevision!==bucket){hudRevision=bucket;hudLayer.setFrame({vertices:presenter.scroll_hud(presenter.motion_hud_label(),...model.extent),glyphVertices:presenter.scroll_hud_glyphs(),draws:presenter.scroll_hud_draws()});}}
        const scrolling=['text-scroll','text-document'].includes(model.presentation);
        if(scrolling)textScrollHud(now,!!(model.resources?.text_scroll||model.resources?.text_document)?.active);
        const layers=(model.order||['base']).flatMap(layer=>({base:presentationLayers.enabled?presentationLayers.base:[staticLayer],document:documentLayers.draws,drawing:[worldLayer],overlay:presentationLayers.enabled?presentationLayers.overlay:[motionLayer],effects:[effectsLayer,modelLayer]})[layer]||[]);
        if(animated)layers.push(motionLayer);
        if(animated||scrolling)layers.push(hudLayer);
        renderer.prepare(layers.filter(layer=>layer!==modelLayer&&layer!==worldLayer));
        renderer.beginFrame();for(const layer of layers)layer.draw();renderer.endFrame();if(fontProbeRequested&&!fontProbed&&(presentationLayers.enabled?presentationLayers.base:[staticLayer]).some(layer=>layer.glyphVertices.length)){fontProbed=true;const result=renderer.probe(presentationLayers.enabled?presentationLayers.base:[staticLayer]);canvas.dataset.fontProbe=JSON.stringify(result);if(!result.passed)throw Error('GPU font probe did not pass: '+JSON.stringify(result));}
        const fontCache=JSON.stringify(renderer.cacheStats);if(fontCache!==lastFontCache){revision.dataset.fontCache=fontCache;lastFontCache=fontCache;}
        const gpuError=gl.getError();if(gpuError!==gl.NO_ERROR&&gpuError!==gl.CONTEXT_LOST_WEBGL)throw new Error('GPU rendering failed.');dirty=false;
        const sample=timings?.drawn(model.epoch);if(sample)requestAnimationFrame(()=>timings.presented(sample,model?.epoch));
        if(animated&&now-lastMetric>=1000){lastMetric=now;revision.dataset.frameStats=presenter.stats();}
      }
    }catch(e){if(!gl.isContextLost()){fatal(e);return;}}
    if(pendingFrameAck){worker.postMessage(pendingFrameAck);pendingFrameAck=null;}
    requestAnimationFrame(frame);
  }
  document.addEventListener('visibilitychange',()=>{presenter.suspend();dirty=true;});canvas.addEventListener('webglcontextlost',e=>{e.preventDefault();graphicsLost=true;graphicsGeneration++;pendingFrameAck=null;renderer.contextLost();documentLayers.clear();presentationLayers.clear();staticLayer.dispose();motionLayer.dispose();hudLayer.dispose();effectsLayer.dispose();modelLayer.dispose();worldLayer.dispose();if(model){model.document=null;model.uiChunks=null;}revision.dataset.graphics='lost';revision.dataset.documentLoading='true';revision.dataset.documentResources='0';revision.dataset.documentGpu=JSON.stringify(documentLayers.stats());controlsLayer.inert=true;moves.clear();for(const id of pointers){if(canvas.hasPointerCapture(id))canvas.releasePointerCapture(id);}pointers.clear();pointerStarts.clear();command({type:'cancel'});worker.postMessage({type:'graphics-lost',generation:graphicsGeneration});connection.textContent='Restoring graphics...';});
  canvas.addEventListener('webglcontextrestored',()=>{try{documentLayers.clear();presentationLayers.clear();createGraphics();graphicsLost=false;if(model?.extent)renderer.setLogicalSize(...model.extent);resize();if(model?.vertices&&!model.reflow)staticLayer.setFrame(model);scrollLabel='';hudRevision=-1;dirty=true;revision.dataset.graphics='ready';controlsLayer.inert=false;connection.textContent=dot.classList.contains('online')?'Live shared space':'Offline · reconnect to confirm current state';worker.postMessage({type:'document-replay',generation:graphicsGeneration});}catch(e){fatal(e);}});requestAnimationFrame(frame);
}catch(e){fatal(e);}
