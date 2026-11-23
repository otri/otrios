// SPDX-License-Identifier: Apache-2.0
// Sole owner of app replicas, input, admission and network leases. All state is RAM-only.
import init,{CanvasApp} from './pkg/otrios_dashboard.js';
import {validRelease} from './session.mjs';
import {prepareUiUpdate} from './ui-update.mjs';
import {MonitoringSession} from './monitoring-session.mjs';
import {DocumentTransfer} from './document-transfer.mjs';
import {PresentationTransfer} from './presentation-transfer.mjs';
const documents=new DocumentTransfer(),presentation=new PresentationTransfer();
let timings=false,navigationTiming=null,graphicsPaused=false,graphicsGeneration=0;
const timingNow=()=>performance.timeOrigin+performance.now();
let inputRevision=0,lastInputRevision=-1,composition=null;
let lastChunked=false;
const modelTextures=new Set();const worldResources=new Set();let worldNamespace=null;
let viewportRevision=0,lastViewportExtent=null,lastTextGeneration=0,lastPaint=0,lastPlacement=0,lastSemantics=0,lastEffects=0,pendingGeometry=false;
let hostUrl,admittedManifest,updateBusy=false;
let app,monitoring,activeRelease,pendingRelease,discoveredRelease,stopped=false,stateOnline=false;
let transportReady=false,transportEpoch=0,stateSends=0,inkSending=false,inkActive=false,inFlight=null,started=false,authenticated=false,lastStall=0;
let browserIdentityReady=false,browserIdentityRefreshPending=false,browserIdentityRetry=null,browserIdentityDelay=1000,chatIdentityReady=false,chatIdentityRequested=false,chatSending=false,collectionSending=false;
let chatLogKey='',spacesSending=false,signingOut=false,transferActor;
function pumpSpaces(){if(transportReady&&!spacesSending){const bytes=app?.spaces_outgoing();if(bytes){spacesSending=true;postMessage({type:'spaces-send',bytes,epoch:transportEpoch},[bytes.buffer]);}}}
function pumpChat(){
  if(app?.space_managed()&&!browserIdentityReady)return;
  if(app?.screen()==='brass-relay'&&!app.space_managed()&&!chatIdentityReady){if(!chatIdentityRequested){chatIdentityRequested=true;postMessage({type:'chat-identity'});}return;}
  if(transportReady&&!chatSending){const bytes=app?.chat_outgoing();if(bytes){chatSending=true;postMessage({type:'chat-send',bytes,epoch:transportEpoch},[bytes.buffer]);}}
}
function pumpCollection(){if(transportReady&&!collectionSending){const bytes=app?.collection_outgoing();if(bytes){collectionSending=true;postMessage({type:'collection-send',bytes,epoch:transportEpoch},[bytes.buffer]);}}}
let firstError=null;
function error(e){if(firstError)return;firstError=String(e);console.error(e);postMessage({type:'error',message:firstError});}
function tick(now,wall){const changed=app.tick(now,wall);if(app.rejected_mount_pending())postMessage({type:'warning',message:'The app update was rejected. The current app is still available.'});return changed;}
// Input and network work continue while the renderer holds its single credit.
// Coalesce dirty requests before crossing Wasm or assembling transferable arrays.
function publish(geometry=true){pendingGeometry ||= geometry;app.request_frame();sendFrame();}
function monitoringAsOf(generated){
  const date=new Date(generated*1000);if(!Number.isFinite(date.getTime()))return null;
  const formatter=new Intl.DateTimeFormat('en-US',{month:'short',day:'2-digit',hour:'2-digit',minute:'2-digit',hourCycle:'h23',timeZoneName:'short'});
  const parts=Object.fromEntries(formatter.formatToParts(date).map(p=>[p.type,p.value]));
  const zone=formatter.resolvedOptions().timeZone==='Asia/Tokyo'?'JST':parts.timeZoneName;
  return `${parts.month} ${parts.day} ${parts.hour}:${parts.minute} ${zone}`;
}
function sendFrame(){
  if(graphicsPaused||inFlight!==null)return;
  const serial=app.begin_frame();if(serial===undefined||serial===null)return;
  inFlight=serial;
  const generated=app.monitoring_generated();
  if(generated!==undefined&&generated!==null){const label=monitoringAsOf(generated);if(label)app.set_monitoring_as_of(generated,label);}
  const geometry=pendingGeometry;pendingGeometry=false;
  syncInk();
  const chat=JSON.parse(app.chat_info());const logKey=chat?`${chat.first_sequence}:${chat.last_sequence}:${chat.messages}:${chat.authors_revision}`:'';if(logKey!==chatLogKey){chatLogKey=logKey;postMessage({type:'chat-log',messages:chat?JSON.parse(app.chat_messages()):[]});}
  const ui=app.ui_ref();
  const plan=ui?JSON.parse(app.prepare_frame()):{revisions:{content:0,placement:0,semantics:0,effects:0},order:[]};
  const revisions=plan.revisions;
  const extent=Array.from(app.viewport_size());
  if(lastViewportExtent&&extent.some((value,index)=>value!==lastViewportExtent[index]))viewportRevision++;
  lastViewportExtent=extent;
  const frame={appearance:app.appearance_preference(),appearanceDark:app.appearance_is_dark(),transferDrop:app.transfer_drop_kind(),inputRevision,serial,order:plan.order,motionViewport:plan.motion,extent,viewportPolicy:JSON.parse(app.viewport_policy()),viewportRevision,screen:app.screen(),path:"/"+app.path(),epoch:app.epoch(),ui,state:app.state_ref(),keyboard:app.keyboard_visible(),editing:app.editing(),authRequired:app.auth_required(),presentation:app.presentation_kind(),intent:Array.from(app.motion_intent()),updates:app.stress_updates(),resources:JSON.parse(app.resource_stats()),focus:JSON.parse(app.focus_state())};
  if(ui&&revisions.effects!==lastEffects){
    frame.effects=app.effect_vertices();lastEffects=revisions.effects;
    frame.model=JSON.parse(app.model_frame());
    if(frame.model){
      frame.model.vertices=app.model_vertices();frame.model.textures=[];
      const wanted=new Set(frame.model.batches.map(b=>b.texture));
      for(const id of modelTextures)if(!wanted.has(id))modelTextures.delete(id);
      for(const batch of frame.model.batches)if(!modelTextures.has(batch.texture)){
        const pixels=app.model_texture(batch.texture);frame.model.textures.push({...batch,id:batch.texture,pixels});modelTextures.add(batch.texture);
      }
    }
  }
  frame.drawing=ui?JSON.parse(app.drawing_frame()):null;
  const worldKey=`${frame.ui}:${frame.epoch}`;
  if(worldNamespace!==worldKey){worldResources.clear();worldNamespace=worldKey;}
  if(frame.drawing){
    const keep=new Set(frame.drawing.keep);for(const id of worldResources)if(!keep.has(id))worldResources.delete(id);
    frame.drawing.upserts=[];
    for(const draw of frame.drawing.draws)if(!worldResources.has(draw.version)){const vertices=app.drawing_vertices(BigInt(draw.version));frame.drawing.upserts.push({version:draw.version,vertices});worldResources.add(draw.version);}
  }else{worldResources.clear();}
  documents.update(ui?JSON.parse(app.document_frame()):null,`${frame.ui}:${frame.epoch}`);
  const chunkMetadata=ui?JSON.parse(app.presentation_frame()):null,chunked=chunkMetadata!==null;
  presentation.update(chunkMetadata,`${frame.ui}:${frame.epoch}`);
  if(chunked!==lastChunked){lastTextGeneration=lastPaint=lastPlacement=0;}
  if(frame.authRequired){frame.path="/"+app.pending_path();frame.title=app.title();}
  if(geometry&&ui){
    frame.textGeneration=revisions.content;
    if(!chunked&&revisions.content!==lastTextGeneration){frame.vertices=app.vertices();frame.glyphVertices=app.glyph_vertices();frame.draws=app.draws();frame.textStyles=app.text_styles();frame.overlayVertices=app.overlay_vertices();frame.overlayGlyphVertices=app.overlay_glyph_vertices();frame.overlayDraws=app.overlay_draws();frame.overlayStyles=app.overlay_styles();}
    if(!chunked&&(revisions.paint!==lastPaint||revisions.content!==lastTextGeneration)){frame.textPaints=app.text_paints();frame.overlayPaints=app.overlay_paints();}
    if(!chunked&&(revisions.placement!==lastPlacement||revisions.content!==lastTextGeneration)){frame.textViews=app.text_views();frame.overlayViews=app.overlay_views();}
    if(revisions.semantics!==lastSemantics||inputRevision!==lastInputRevision||chunked!==lastChunked){frame.reflow=app.reflow_frame();frame.text=app.text();frame.title=app.title();frame.snapshot=frame.state;frame.layout=frame.ui;frame.inputs=JSON.parse(app.text_inputs());frame.controls=Array.from(app.controls(),id=>({id,label:app.label(id),bounds:Array.from(app.bounds(id)),disabled:app.auth_required(),value:app.control_value(id),role:app.control_is_checkbox(id)?'checkbox':Number.isFinite(app.control_value(id))?'slider':'button',checked:app.control_checked(id),toggle:app.control_is_toggle(id),draggable:app.control_draggable(id)}));}
    lastTextGeneration=revisions.content;lastPaint=revisions.paint;lastPlacement=revisions.placement;lastSemantics=revisions.semantics;lastInputRevision=inputRevision;lastChunked=chunked;
  }

  if(timings){frame.timing=geometry&&frame.ui&&navigationTiming?.epoch===frame.epoch?{...navigationTiming,frameReady:timingNow()}:null;}
  if(frame.timing&&navigationTiming?.id===frame.timing.id)navigationTiming=null;
  frame.graphicsGeneration=graphicsGeneration;frame.document=documents.take(id=>({glyphVertices:app.document_chunk_vertices(id),vertices:app.document_chunk_geometry(id)}));
  frame.uiChunks=presentation.take((layer,id)=>({vertices:app.presentation_chunk_vertices(layer,id),glyphVertices:app.presentation_chunk_glyphs(layer,id),draws:app.presentation_chunk_draws(layer,id),textStyles:app.presentation_chunk_styles(layer,id)}));
  const transfer=[...(frame.drawing?frame.drawing.upserts.map(u=>u.vertices.buffer):[]),...frame.uiChunks.upserts.flatMap(u=>[u.vertices.buffer,u.glyphVertices.buffer,u.draws.buffer,u.textStyles.buffer]),...frame.uiChunks.base.flatMap(d=>[d.views.buffer,d.paints.buffer]),...frame.uiChunks.overlay.flatMap(d=>[d.views.buffer,d.paints.buffer]),...(frame.textPaints?[frame.textPaints.buffer,frame.overlayPaints.buffer]:[]),...(frame.effects?[frame.effects.buffer]:[]),...(frame.model?[frame.model.vertices.buffer,...frame.model.textures.map(t=>t.pixels.buffer)]:[]),...(frame.vertices?[frame.vertices.buffer,frame.glyphVertices.buffer,frame.draws.buffer,frame.textStyles.buffer,frame.overlayVertices.buffer,frame.overlayGlyphVertices.buffer,frame.overlayDraws.buffer,frame.overlayStyles.buffer]:[]),...(frame.textViews?[frame.textViews.buffer,frame.overlayViews.buffer]:[]),...frame.document.upserts.flatMap(u=>[u.glyphVertices.buffer,u.vertices.buffer])];
  postMessage({type:'frame',...frame},transfer);
}
function clearPresentation(){modelTextures.clear();worldResources.clear();chatLogKey='';composition=null;documents.reset();presentation.reset();lastChunked=false;syncInk();lastTextGeneration=lastPaint=lastPlacement=lastSemantics=lastEffects=0;postMessage({type:'clear-private'});}
async function signOut(){if(signingOut)return;signingOut=true;transportReady=false;dropPrivate();app.set_session_controls(false);publish();const done=await monitoring.logout();signingOut=false;if(done)postMessage({type:'transport-reconnect'});else postMessage({type:'warning',message:'Could not finish signing out. Reload to retry.'});}
function dropPrivate(){if(!app.private())return;app.clear_private();clearPresentation();}
function outgoing(){const clipboard=JSON.parse(app.take_clipboard_write());if(clipboard)postMessage({type:'clipboard-write',...clipboard});const actor=app.transfer_actor();if(actor!==transferActor){transferActor=actor;postMessage({type:'transfer-reset'});}const task=JSON.parse(app.take_transfer_task());if(task)postMessage({type:'transfer-task',task});if(transportReady)while(stateSends<4){const mountEpoch=timings?app.pending_mount_epoch():0,bytes=app.outgoing();if(!bytes)break;let timing;if(navigationTiming&&mountEpoch&&app.pending_mount_epoch()===0){navigationTiming.epoch=mountEpoch;navigationTiming.mountQueued=timingNow();timing={...navigationTiming};}stateSends++;postMessage({type:'state-send',bytes,epoch:transportEpoch,...(timing?{timing}:{})},[bytes.buffer]);}pumpChat();pumpCollection();pumpSpaces();const download=JSON.parse(app.take_chat_download());if(download){const [asset,data]=download,bytes=Uint8Array.from(data);postMessage({type:'chat-download',epoch:app.epoch(),name:asset.name,bytes},[bytes.buffer]);}}
function reloadReady(){return !composition&&!app.input_busy()&&(!stateOnline||app.reload_ready());}
function release(message){
  const r=message.release;if(!validRelease(r))return;
  if(activeRelease&&activeRelease!==r.id){if(pendingRelease?.id===r.id)return;pendingRelease=r;const isCurrent=()=>pendingRelease===r&&!stopped;
    Promise.resolve().then(async()=>{
      updateBusy=true;
      try{
        const update=await prepareUiUpdate(hostUrl,activeRelease,r.id,admittedManifest);
        while(isCurrent()&&(!reloadReady()||(update&&(!stateOnline||!app.can_update_catalog()))))await new Promise(resolve=>setTimeout(resolve,100));
        if(!isCurrent())return;
        if(update){
          const changesView=app.update_catalog(update.bytes);outgoing();
          while(isCurrent()&&app.catalog_update_pending())await new Promise(resolve=>setTimeout(resolve,25));
          if(!isCurrent())return;
          if(app.catalog_hash()!==update.hash)throw Error('UI candidate rejected; retaining current view');
          activeRelease=r.id;admittedManifest=update.manifest;pendingRelease=null;publish(changesView);postMessage({type:'release-id',id:r.id,uiOnly:true});return;
        }
        postMessage({type:'release-candidate',entry:r.web_entry});
      }catch(e){postMessage({type:'warning',message:String(e)});if(isCurrent())pendingRelease=null;}
      finally{updateBusy=false;}
    });return;}
  pendingRelease=null;
  activeRelease=r.id;postMessage({type:'release-id',id:r.id});
}
function applyAuthenticationStatus(state){
      if(!state.authenticated&&authenticated&&app.private()){dropPrivate();app.navigate('');outgoing();}
      const signedIn=state.authenticated&&!authenticated,identityReady=!!state.browserIdentity&&!browserIdentityReady;authenticated=state.authenticated;
      browserIdentityReady=!!state.browserIdentity;
      if(signedIn&&app.auth_required())app.retry_mount();
      if(signedIn||identityReady)postMessage({type:'transport-reconnect'});
      const accessChanged=app.set_private_access(authenticated);
      const chromeChanged=app.set_session_controls(authenticated)||accessChanged;
      postMessage({type:'monitoring-auth',...state});publish(chromeChanged);
}
// A new worker can briefly reach an older authority during signed cutover.
// Retry cookie discovery with one request/timer and capped exponential pacing;
// no guest join is allowed until the current authority confirms readiness.
function refreshBrowserIdentity(){
  if(stopped||!monitoring||browserIdentityReady||browserIdentityRefreshPending||browserIdentityRetry!==null)return;
  browserIdentityRefreshPending=true;
  monitoring.refresh().catch(()=>monitoring.status({error:'Sign-in status is temporarily unavailable. Retrying…'})).finally(()=>{
    browserIdentityRefreshPending=false;
    if(stopped||browserIdentityReady)return;
    browserIdentityRetry=setTimeout(()=>{browserIdentityRetry=null;refreshBrowserIdentity();},browserIdentityDelay);
    browserIdentityDelay=Math.min(browserIdentityDelay*2,30000);
  });
}
function connect(){stateOnline=false;transportReady=false;postMessage({type:'transport-ready'});}
function receiveState(bytes,receivedAt){try{
  const workerReceived=timings?timingNow():0;
  const changed=app.receive(bytes);if(navigationTiming?.epoch===app.epoch()&&!navigationTiming.qualified){Object.assign(navigationTiming,{receivedAt,workerReceived,qualified:timingNow(),responseBytes:bytes.length});}if(app.take_collection_revoked()||changed&&!app.ui_ref())clearPresentation();
  if(app.auth_required()){dropPrivate();monitoring.refresh().catch(()=>{});publish(false);}else publish(changed);
  stateOnline=true;outgoing();postMessage({type:'online',online:true});
}catch(e){
  if(app.rejected_mount_pending()){
    try{outgoing();publish();postMessage({type:'warning',message:'The app update was rejected. The current app is still available.'});}catch(recoveryError){error(recoveryError);postMessage({type:'transport-reconnect'});}
  }else{error(e);postMessage({type:'transport-reconnect'});}
}}
function wantsInk(){return !stopped&&app?.ui_ref()&&['touch-pad','shared-ink'].includes(app.presentation_kind());}
function syncInk(){const active=!!wantsInk();if(active!==inkActive){inkActive=active;postMessage({type:'ink-subscribe',active});}}
function navigate(screen){
  if(app.auth_required())app.clear_private();
  app.navigate(screen||'');
}
onmessage=async({data:m})=>{try{
  if(m.type==='release-discovered'){if(validRelease(m.release)){discoveredRelease=m.release;if(app&&started)release(m);}return;}
  if(m.type==='start'){
    if(started)throw Error('App host is already initialized');started=true;timings=!!m.timings;if(timings)navigationTiming={id:0,workerStarted:timingNow()};await init({module_or_path:m.wasmModule});hostUrl=m.moduleUrl||location.href;admittedManifest=m.manifest;app=new CanvasApp();app.set_appearance(m.appearance||'system',m.systemDark!==false);app.set_layout_viewport(...(m.layoutViewport||m.viewport||[1280,800]));app.set_viewport(...(m.viewport||[1280,800]));app.set_font(m.fontBytes,m.fontHash);app.admit_catalog(m.catalogBytes);app.configure_spaces(m.space||undefined);app.set_transfer_host(new URL(hostUrl).origin,true,true,!!m.clipboard);activeRelease=m.release;
    app.set_reduced_motion(!!m.reducedMotion);
    for(const name of ['otrios-demo-v3','otrios-dashboard-v2'])try{indexedDB.deleteDatabase(name);}catch{}
    monitoring=new MonitoringSession({onStatus:applyAuthenticationStatus});
    navigate(m.screen);connect();refreshBrowserIdentity();
    if(discoveredRelease)release({release:discoveredRelease});
    setInterval(()=>{try{const now=performance.now(),before=app.stress_updates(),changed=tick(now,Date.now()/1000),stressed=app.stress_tick(now);if(changed||stressed||documents.needsMore)publish();else if(app.stress_updates()!==before)publish(false);const stall=app.stress_stall_ms();if(stall&&now-lastStall>=1000){lastStall=now;const until=performance.now()+stall;while(performance.now()<until){/* Deliberately stall only the app worker. */}}syncInk();if(wantsInk()&&transportReady&&!inkSending){const ink=app.ink_outgoing(now);if(ink.length){inkSending=true;postMessage({type:'ink-send',bytes:ink,epoch:transportEpoch},[ink.buffer]);}}outgoing();}catch(e){error(e);}},8);return;
  }
  if(m.type==='frame-ack'){if(m.serial!==inFlight||!app.frame_presented(m.serial))return;documents.ack(m.documentToken);presentation.ack(m.presentationToken);inFlight=null;sendFrame();return;}
  if(m.type==='graphics-lost'){modelTextures.clear();worldResources.clear();graphicsGeneration=m.generation??graphicsGeneration+1;graphicsPaused=true;if(inFlight!==null)app.frame_presented(inFlight);inFlight=null;documents.reset();presentation.reset();lastChunked=false;lastTextGeneration=lastPaint=lastPlacement=lastSemantics=lastEffects=0;return;}
  if(m.type==='document-replay'){modelTextures.clear();worldResources.clear();if(m.generation!==undefined&&m.generation!==graphicsGeneration)return;graphicsPaused=false;documents.reset();presentation.reset();lastChunked=false;lastTextGeneration=lastPaint=lastPlacement=lastSemantics=lastEffects=0;if(app)publish();return;}
  if(!app)return;
  if(m.type==='transfer-reply'){try{if(app.receive_transfer(m.id,m.reply))publish();}catch{if(app.receive_transfer(m.id,JSON.stringify({type:'failed',message:'The transfer reply was invalid. Close and try again.'})))publish();}outgoing();return;}
  if(m.type==='transport'){
    if(stopped)return;const was=transportReady,changed=m.epoch!==transportEpoch;transportReady=m.ready;transportEpoch=m.epoch;if(changed){stateSends=0;inkSending=false;chatSending=false;collectionSending=false;spacesSending=false;}
    if(transportReady&&(!was||changed)){app.reset_connection();outgoing();syncInk();}
    if(!transportReady){app.chat_disconnected();chatSending=false;stateOnline=false;postMessage({type:'online',online:false});}return;
  }
  if(m.type==='state-frame'){try{if(!stopped&&transportReady&&m.epoch===transportEpoch)receiveState(m.bytes,m.receivedAt);}finally{postMessage({type:'state-frame-ack',epoch:m.epoch});}return;}
  if(m.type==='ink-frame'){try{if(transportReady&&m.epoch===transportEpoch&&wantsInk()&&app.receive_ink(m.bytes,performance.now()))publish();}finally{postMessage({type:'ink-frame-ack',epoch:m.epoch});}return;}
  if(m.type==='chat-frame'){try{if(transportReady&&m.epoch===transportEpoch){const changed=app.receive_chat(m.bytes);if(app.take_collection_revoked())clearPresentation();if(changed)publish();}}finally{postMessage({type:'chat-frame-ack',epoch:m.epoch});}outgoing();return;}
  if(m.type==='spaces-frame'){try{if(transportReady&&m.epoch===transportEpoch){const changed=app.receive_spaces(m.bytes);stateOnline=true;postMessage({type:'online',online:true});if(app.take_collection_revoked())clearPresentation();if(changed)publish(app.spaces_ui());}}finally{postMessage({type:'spaces-frame-ack',epoch:m.epoch});}outgoing();return;}
  if(m.type==='spaces-send-ack'){if(m.epoch===transportEpoch){spacesSending=false;pumpSpaces();}return;}
  if(m.type==='collection-frame'){try{if(transportReady&&m.epoch===transportEpoch){const changed=app.receive_collection(m.bytes);if(app.take_collection_revoked())clearPresentation();if(changed)publish();}}finally{postMessage({type:'collection-frame-ack',epoch:m.epoch});}outgoing();return;}
  if(m.type==='collection-send-ack'){if(m.epoch===transportEpoch){collectionSending=false;pumpCollection();}return;}
  if(m.type==='chat-send-ack'){if(m.epoch===transportEpoch){chatSending=false;pumpChat();}return;}
  if(m.type==='chat-identity-ready'){chatIdentityReady=true;outgoing();return;}
  if(m.type==='state-send-ack'){if(m.epoch===transportEpoch){stateSends=Math.max(0,stateSends-1);outgoing();}return;}
  if(m.type==='ink-send-ack'){if(m.epoch===transportEpoch)inkSending=false;return;}

  if(m.type==='release-commit'){const r=pendingRelease;if(!r||r.web_entry!==m.entry){postMessage({type:'release-retry',entry:m.entry});return;}while(pendingRelease===r&&!reloadReady())await new Promise(resolve=>setTimeout(resolve,100));if(pendingRelease!==r){postMessage({type:'release-retry',entry:m.entry});return;}stopped=true;transportReady=false;syncInk();postMessage({type:'release',entry:r.web_entry});return;}
  const workerStarted=timings?timingNow():0;
  const pointerCommand=['pointer','pointer-batch'].includes(m.type);
  if(!pointerCommand)tick(performance.now(),Date.now()/1000);let changed=false;
  const applyPointer=args=>{app.drawing_sample(Number.isFinite(args[5])?args[5]:0,args[6]===true);return app.pointer(m.epoch??app.epoch(),...args.slice(0,4),Number.isFinite(args[4])?Math.max(0,args[4]-(performance.timeOrigin||0)):performance.now());};
  if(['pointer','pointer-batch','activate','adjust','map-scroll','drawing-camera','focus-control','focus-next','focus-key'].includes(m.type)&&m.viewportRevision!==undefined&&m.viewportRevision!==viewportRevision){postMessage({type:'command-ack'});return;}
  switch(m.type){
    case 'viewport':if(!m.preserveInput)app.cancel_input();if(m.layoutViewport)app.set_layout_viewport(...m.layoutViewport);changed=app.set_viewport(...m.size);changed=!!app.ui_ref()||changed;break;
    case 'reduced-motion':app.set_reduced_motion(!!m.reduced);changed=true;break;
    case 'login':monitoring.login(m.username,m.password);break;
    case 'logout':signOut();changed=true;break;
    case 'pointer':if(!app.ui_ref())break;changed=applyPointer(m.args);break;
    case 'pointer-batch':if(!app.ui_ref())break;if(!Array.isArray(m.samples)||m.samples.length>64)throw Error('Pointer batch limit');for(const args of m.samples)changed=applyPointer(args)||changed;break;
    case 'transfer-file-drop':if(m.epoch===app.epoch()){changed=app.drop_transfer_file();const task=JSON.parse(app.take_transfer_task());if(task)postMessage({type:'transfer-task',task,file:m.file});}break;
    case 'transfer-url-drop':if(m.epoch===app.epoch())changed=app.drop_transfer_url(m.url);break;
    case 'chat-attachment':changed=app.send_chat_attachment(m.epoch,m.name,m.bytes);break;
    case 'activate':if(!app.ui_ref())break;changed=app.activate(m.epoch??app.epoch(),m.id);break;
    case 'adjust':if(!app.ui_ref())break;if(m.epoch===undefined||m.epoch===app.epoch())changed=app.adjust_control(m.id,m.dx,m.dy);break;
    case 'appearance':app.set_appearance(m.preference,m.systemDark);publish();break;
    case 'navigate':if(updateBusy&&app.catalog_update_pending())break;navigate(m.screen);changed=true;break;
    case 'back':changed=app.back();break;
    case 'focus-control':changed=app.focus_control(m.epoch,m.id,!!m.visible);break;
    case 'focus-next':changed=app.focus_next(m.epoch,!!m.backward);break;
    case 'focus-key':changed=app.focus_key(m.epoch,m.key);break;
    case 'text-focus':changed=app.focus_control(m.epoch,m.id,!!m.visible);changed=app.activate(m.epoch,m.id)||changed;break;
    case 'text-input':changed=app.replace_text_input(m.epoch,m.id,m.text,m.cursor,m.anchor,!!m.selectionOnly);changed=app.scroll_text_input(m.epoch,m.id,m.scroll||0)||changed;break;
    case 'drawing-panel-scroll':changed=app.scroll_drawing_panel(m.epoch,m.delta);break;
    case 'drawing-action':changed=app.drawing_action(m.epoch,m.code);break;
    case 'clipboard-copy':if(m.epoch===app.epoch())changed=app.copy_text();break;
    case 'clipboard-paste':changed=app.paste_text(m.epoch,m.text);break;
    case 'clipboard-write-text':changed=m.id!==undefined?app.import_text_input_clipboard(m.epoch,m.id,m.text):app.write_clipboard_text(m.epoch,m.text,!!m.export);break;
    case 'clipboard-host-result':changed=app.clipboard_host_result(BigInt(m.generation),!!m.ok);break;
    case 'drawing-camera':changed=m.factor!==undefined?app.zoom_drawing(m.epoch,m.factor,...m.position):app.pan_drawing(m.epoch,...m.delta,!!m.active);break;
    case 'map-scroll':changed=Array.isArray(m.position)?app.scroll_at(m.epoch,m.delta,...m.position):app.scroll_map(m.epoch,m.delta);break;
    case 'text-scroll':changed=app.scroll_text_input(m.epoch,m.id,m.scroll);break;
    case 'text-submit':changed=app.text_input_key(m.epoch,m.id,'Submit');break;
    case 'text-enter':changed=app.text_input_key(m.epoch,m.id,'Enter');break;
    case 'text-tab':changed=app.focus_next(m.epoch,!!m.backward);break;
    case 'text-cancel':changed=app.cancel_text_input(m.epoch,m.id);break;
    case 'text-blur':changed=app.blur_text_input(m.epoch,m.id);break;
    case 'text-composition':if(m.epoch===app.epoch())composition=m.active?{epoch:m.epoch,id:m.id}:null;break;
    case 'key':if(app.editing())changed=app.key(m.key,m.select);break;
    case 'text':if(app.editing())changed=app.type_text(m.text);break;
    case 'cancel':changed=app.cancel_input();break;
    case 'reload':app.open(app.ui_ref(),app.state_ref());changed=true;break;
  }
  if(m.inputRevision){inputRevision=Math.max(inputRevision,m.inputRevision);changed=true;}
  if(composition&&composition.epoch!==app.epoch())composition=null;
  if(pointerCommand)changed=tick(performance.now(),Date.now()/1000)||changed;
  if(app.take_sign_out()){signOut();changed=true;}
  app.take_sign_in();
  const upload=app.take_chat_upload_request();if(upload!==undefined&&upload!==null)postMessage({type:'choose-chat-file',epoch:upload});
  const selectedSpace=app.take_space_switch();if(selectedSpace){app.select_space(selectedSpace);clearPresentation();postMessage({type:'space-switch',space:selectedSpace});changed=false;}
  if(timings&&m.timing&&app.pending_mount_epoch())navigationTiming={...m.timing,workerStarted};
  if(changed)publish();outgoing();postMessage({type:'command-ack'});
}catch(e){error(e);postMessage({type:'command-ack'});}};
