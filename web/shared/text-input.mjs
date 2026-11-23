// SPDX-License-Identifier: Apache-2.0
// Real HTML editing surfaces; the worker remains the owner of committed text.
import {semanticBounds} from './viewport.mjs';
export function selection(input){
  const start=input.selectionStart??0,end=input.selectionEnd??start;
  return input.selectionDirection==='backward'?{cursor:start,anchor:end}:{cursor:end,anchor:start};
}
export function canReconcile(localRevision,frameRevision,composing){return !composing&&frameRevision>=localRevision;}
export class TextInputs {
  constructor(layer,send,focusVisible=()=>false){this.layer=layer;this.send=send;this.focusVisible=focusVisible;this.fields=new Map();this.revision=0;this.focusedKey=null;this.frameRevision=0;this.frameSerial=null;this.focusProjection=null;new ResizeObserver(()=>this.resize()).observe(layer);document.addEventListener('selectionchange',()=>{for(const s of this.fields.values())if(s.input===document.activeElement)this.commit(s);});}
  resize(){for(const s of this.fields.values())s.input.style.transform=`scale(${this.layer.getBoundingClientRect().width/s.extent[0]})`;}
  get composing(){return [...this.fields.values()].some(s=>s.composing);}
  clear(){for(const s of this.fields.values()){if(s.composing)this.emit(s,'text-composition',{active:false});s.composing=false;s.removed=true;s.input.value='';s.input.remove();}this.fields.clear();this.focusedKey=null;}
  emit(s,type,extra={}){s.revision=++this.revision;this.send({type,epoch:s.epoch,id:s.id,inputRevision:s.revision,...extra});}
  commit(s){
    if(s.removed||s.suspended||s.composing)return;
    const value=s.input.value,range=selection(s.input),snapshot=JSON.stringify([value,range.cursor,range.anchor]);
    if(snapshot===s.sent)return;
    const selectionOnly=value===s.value;s.value=value;s.sent=snapshot;this.emit(s,'text-input',{text:value,selectionOnly,scroll:s.input.scrollTop,...range});
  }
  finishComposition(s){if(!s.composing)return;s.composing=false;s.ended=performance.now();this.commit(s);this.emit(s,'text-composition',{active:false});}
  create(d,epoch,label){
    const input=document.createElement(d.multiline?'textarea':'input');
    const s={input,epoch,id:d.id,revision:0,composing:false,removed:false,sent:null,ended:-Infinity,allowLineBreak:false};
    input.className='canvas-editor';input.dataset.sceneNode=String(d.id);input.dataset.epoch=String(epoch);
    if(!d.multiline)input.type=d.secret?'password':'text';
    input.setAttribute('aria-label',label);input.autocomplete=d.secret?'current-password':'off';input.spellcheck=!d.secret;
    input.maxLength=d.max_bytes;
    if(d.multiline)input.placeholder='Message...';
    input.enterKeyHint=d.multiline?(d.enter_submits===false?'enter':'send'):'done';input.setAttribute('autocapitalize',d.secret?'none':'sentences');
    input.addEventListener('focus',()=>{if(s.removed||this.syncingFocus)return;if(s.suspended){input.blur();return;}this.emit(s,'text-focus',{visible:this.focusVisible()});s.sent=null;});
    input.addEventListener('copy',event=>{if(d.secret||s.removed||s.suspended)return;const text=input.value.slice(input.selectionStart,input.selectionEnd);if(text)this.send({type:'clipboard-write-text',epoch:s.epoch,id:s.id,text,export:false});});
    input.addEventListener('paste',event=>{if(d.secret||s.removed||s.suspended)return;const text=event.clipboardData?.getData('text/plain');if(text)this.send({type:'clipboard-write-text',epoch:s.epoch,id:s.id,text,export:false});});
    input.addEventListener('input',e=>{if(!e.isComposing)this.commit(s);});
    input.addEventListener('scroll',()=>{if(!s.removed&&!s.suspended&&!s.composing&&document.activeElement===input)this.emit(s,'text-scroll',{scroll:input.scrollTop});});
    input.addEventListener('select',()=>{if(document.activeElement===input)this.commit(s);});
    input.addEventListener('compositionstart',()=>{if(s.removed||s.suspended)return;s.composing=true;this.emit(s,'text-composition',{active:true});});
    input.addEventListener('compositionend',()=>this.finishComposition(s));
    input.addEventListener('blur',()=>{if(s.removed||s.suspended||this.syncingFocus)return;this.finishComposition(s);this.commit(s);this.emit(s,'text-blur');});
    const enter=()=>{if(s.removed||s.suspended)return;this.commit(s);this.emit(s,'text-enter');if(!d.multiline){s.suspended=true;input.blur();}};
    input.addEventListener('keydown',e=>{
      if(e.key==='Escape')e.stopPropagation();
      if(e.isComposing||s.composing||e.keyCode===229)return;
      if(e.key==='Escape'){
        e.preventDefault();
        if(s.removed||s.suspended||performance.now()-s.ended<=50)return;
        // No raw snapshot or blur follows cancellation, including queued DOM events.
        s.suspended=true;this.emit(s,'text-cancel');input.blur();return;
      }
      if(s.removed||s.suspended)return;
      if(e.key==='Tab'){
        e.preventDefault();e.stopPropagation();this.commit(s);
        this.emit(s,'text-tab',{backward:!!e.shiftKey});return;
      }
      if(e.key==='Enter'&&(e.ctrlKey||e.metaKey)&&d.enter_submits===false){e.preventDefault();this.commit(s);this.emit(s,'text-submit');return;}
      s.allowLineBreak=e.key==='Enter'&&(e.shiftKey||d.enter_submits===false);
      if(e.key==='Enter'&&!e.shiftKey&&d.enter_submits!==false){e.preventDefault();s.enterHandled=true;if(performance.now()-s.ended>50)enter();}
    });
    input.addEventListener('beforeinput',e=>{
      if(d.enter_submits!==false&&['insertParagraph','insertLineBreak'].includes(e.inputType)&&!e.isComposing&&!s.composing&&!s.allowLineBreak){e.preventDefault();if(!s.enterHandled&&performance.now()-s.ended>50)enter();}
    });
    input.addEventListener('keyup',()=>{s.allowLineBreak=false;s.enterHandled=false;});
    this.layer.append(input);return s;
  }
  accept(frame){
    if(!frame.inputs)return;
    if(frame.serial!==undefined&&this.frameSerial!==null&&frame.serial<=this.frameSerial)return;
    // Capture native edits before comparing revisions. Ignore an entire stale
    // projection: its membership and focus are just as stale as its text.
    for(const s of this.fields.values())if(s.input===document.activeElement)this.commit(s);
    const revision=frame.inputRevision||0;
    if(revision<this.revision||revision<this.frameRevision)return;
    this.frameRevision=revision;if(frame.serial!==undefined)this.frameSerial=frame.serial;
    const wanted=new Set(frame.inputs.map(d=>`${frame.epoch}:${d.id}`));
    for(const [key,s] of this.fields)if(!wanted.has(key)){if(s.composing)this.emit(s,'text-composition',{active:false});s.composing=false;s.removed=true;s.input.value='';s.input.remove();this.fields.delete(key);}
    const labels=new Map(frame.controls.map(c=>[c.id,c.label]));
    for(const d of frame.inputs){
      const key=`${frame.epoch}:${d.id}`;let s=this.fields.get(key);
      if(!s){s=this.create(d,frame.epoch,labels.get(d.id)||'Text');this.fields.set(key,s);}
      const input=s.input;input.setAttribute('aria-label',labels.get(d.id)||'Text');Object.assign(input.style,semanticBounds(d.bounds,frame.extent));
      // Keep the computed font at its logical size (>=16px), then scale the
      // complete editor with the scene. This avoids iOS focus auto-zoom without
      // disabling the user's pinch zoom or changing shared font metrics.
      s.extent=frame.extent;input.style.width=`${d.bounds[2]}px`;input.style.height=`${d.bounds[3]}px`;
      input.style.fontSize=`${d.font_size}px`;input.style.lineHeight=`${d.line_height}px`;
      input.style.padding=[d.inset[1],d.inset[2],d.inset[3],d.inset[0]].map(v=>`${v}px`).join(' ');
      input.style.transform=`scale(${this.layer.getBoundingClientRect().width/frame.extent[0]})`;
      input.disabled=!!frame.authRequired;
      if(canReconcile(s.revision,frame.inputRevision||0,s.composing)){
        if(input.value!==d.value)input.value=d.value;
        const start=Math.min(d.cursor,d.anchor),end=Math.max(d.cursor,d.anchor),direction=d.cursor<d.anchor?'backward':'forward';
        if(input.selectionStart!==start||input.selectionEnd!==end||input.selectionDirection!==direction)input.setSelectionRange(start,end,direction);
        s.value=input.value;s.sent=JSON.stringify([input.value,d.cursor,d.anchor]);s.suspended=false;
      }
    }
  }
  // Focus ownership remains in the shared responder system. Native inputs only
  // supply the platform keyboard, selection and IME for its selected responder.
  mirrorFocus(frame,fallback){
    const focus=frame.focus;if(!focus)return false;
    const projection=JSON.stringify([frame.ui,frame.epoch,focus.revision]);
    if(projection===this.focusProjection)return true;
    if(document.querySelector?.('dialog[open]'))return false;
    for(const s of this.fields.values())if(s.input===document.activeElement)this.commit(s);
    if(this.composing||(frame.inputRevision||0)<this.revision||
      (frame.serial!==undefined&&this.frameSerial!==null&&frame.serial<this.frameSerial))return false;
    const key=focus.id===null?null:`${frame.epoch}:${focus.id}`;
    const next=this.fields.get(key);
    if(frame.inputs?.some(d=>d.id===focus.id)&&!next)return false;
    const target=next?.input||fallback;
    if((focus.id!==null&&!target)||target?.disabled||next?.suspended)return false;
    for(const [fieldKey,s]of this.fields)s.input.dataset.focusVisible=String(fieldKey===key&&focus.visible);
    this.syncingFocus=true;
    try{if(target&&document.activeElement!==target)target.focus({preventScroll:true});}
    finally{this.syncingFocus=false;}
    this.focusedKey=key;this.focusProjection=projection;return true;
  }
}

// Bound a stalled device clipboard write to one in-flight snapshot and the
// newest pending replacement. Generation admission remains in the core owner.
export class TextClipboardWrites {
  constructor(write,complete){this.write=write;this.complete=complete;this.pending=null;this.running=false;}
  submit(item){this.pending=item;void this.drain();}
  clear(){this.pending=null;}
  async drain(){
    if(this.running)return;this.running=true;
    try{while(this.pending){const item=this.pending;this.pending=null;let ok=false;try{await this.write(item.text);ok=true;}catch{}this.complete({type:'clipboard-host-result',generation:item.generation,ok});}}
    finally{this.running=false;}
  }
}
