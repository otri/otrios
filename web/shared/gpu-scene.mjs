// SPDX-License-Identifier: Apache-2.0
import {worldVertex,worldFragment,gridVertex,gridFragment} from './world-shaders.mjs';
// Shared WebGL1 host for retained geometry and analytic quadratic glyph quads.
import {slugVertex,slugFragment} from './slug-shaders.mjs';
import {modelVertex,modelFragment} from './model-shaders.mjs';
const MAX_FLOATS=8*1024*1024,MAX_GLYPH_VERTICES=65536;
const DECODE_SRGB='vec3 decodeSrgb(vec3 c){vec3 lo=c/12.92;vec3 hi=pow((c+0.055)/1.055,vec3(2.4));return vec3(c.r<=0.04045?lo.r:hi.r,c.g<=0.04045?lo.g:hi.g,c.b<=0.04045?lo.b:hi.b);}';

export function srgbToLinear(value){return value<=0.04045?value/12.92:((value+0.055)/1.055)**2.4;}
export function linearToSrgb(value){return value<=0.0031308?12.92*value:1.055*value**(1/2.4)-0.055;}
function floats(value,stride,label){
  if(!(value instanceof Float32Array)||value.length%stride||value.length>MAX_FLOATS)throw Error(`Invalid ${label} buffer`);
  for(const number of value)if(!Number.isFinite(number))throw Error(`Nonfinite ${label} value`);
  return value;
}
function halfFloats(values){
  const scratch=new Float32Array(1),bits=new Uint32Array(scratch.buffer),result=new Uint16Array(values.length);
  for(let i=0;i<values.length;i++){
    if(Math.abs(values[i])>65504)throw Error('Font curve exceeds half-float range');
    scratch[0]=values[i];const b=bits[0],sign=(b>>>16)&0x8000,exponent=(b>>>23)&255,mantissa=b&0x7fffff;
    if(exponent<102){result[i]=sign;continue;}
    const shift=exponent<113?126-exponent:13,m=exponent<113?mantissa|0x800000:mantissa;
    let base=m>>>shift;const remainder=m&((1<<shift)-1),midpoint=1<<(shift-1);
    if(remainder>midpoint||(remainder===midpoint&&(base&1)))base++;
    result[i]=sign+(exponent<113?base:((exponent-112)<<10)+base);
  }
  return result;
}
function compile(gl,type,source){
  const shader=gl.createShader(type);if(!shader)throw Error('Unable to allocate a GPU shader');
  gl.shaderSource(shader,source);gl.compileShader(shader);
  if(!gl.getShaderParameter(shader,gl.COMPILE_STATUS)){const reason=gl.getShaderInfoLog(shader);gl.deleteShader(shader);throw Error(`GPU shader compilation failed: ${reason}`);}
  return shader;
}
function program(gl,vertex,fragment){
  const v=compile(gl,gl.VERTEX_SHADER,vertex);let f,p;
  try{f=compile(gl,gl.FRAGMENT_SHADER,fragment);p=gl.createProgram();if(!p)throw Error('Unable to allocate a GPU program');gl.attachShader(p,v);gl.attachShader(p,f);gl.linkProgram(p);if(!gl.getProgramParameter(p,gl.LINK_STATUS))throw Error(`GPU program linking failed: ${gl.getProgramInfoLog(p)}`);return p;}
  catch(error){if(p)gl.deleteProgram(p);throw error;}
  finally{gl.deleteShader(v);if(f)gl.deleteShader(f);}
}
function required(gl,p,name){const value=gl.getUniformLocation(p,name);if(value===null)throw Error(`Missing GPU uniform ${name}`);return value;}
function attribute(gl,p,name){const value=gl.getAttribLocation(p,name);if(value<0)throw Error(`Missing GPU attribute ${name}`);return value;}
const ATLAS_SIZE=1024,MAX_CACHE_ENTRIES=4096;
// Emoji alpha masks occupy independently populated pages, never the analytic cache.
// A slot may be evicted only immediately before its replacement is drawn. No
// retained vertex buffer stores atlas UVs, so recycling cannot stale a frame.
export class EmojiAtlas {
  constructor(gl,raster,tileSize=64){
    if(typeof raster!=='function'||!Number.isInteger(tileSize)||tileSize<16||tileSize>256)throw Error('Invalid emoji raster provider');
    this.gl=gl;this.raster=raster;this.tileSize=tileSize;this.cell=tileSize+4;this.columns=Math.floor(ATLAS_SIZE/this.cell);this.pageSlots=this.columns**2;this.pages=[];this.entries=new Map();this.capacity=this.pageSlots*4;this.stats={hits:0,misses:0,evictions:0,bytes:0};
  }
  get(id){
    if(!Number.isInteger(id)||id<0)throw Error('Invalid emoji glyph ID');
    if(this.entries.has(id)){const tile=this.entries.get(id);this.entries.delete(id);this.entries.set(id,tile);this.stats.hits++;return tile;}
    const pixels=this.raster(id),size=this.tileSize;if(!(pixels instanceof Uint8Array)||pixels.length!==size*size)throw Error('Invalid emoji raster payload');
    let tile;
    if(this.entries.size===this.capacity){const oldest=this.entries.keys().next().value;tile=this.entries.get(oldest);this.entries.delete(oldest);this.stats.evictions++;}
    else{const slot=this.entries.size,page=Math.floor(slot/this.pageSlots),local=slot%this.pageSlots;tile={page,x:local%this.columns*this.cell,y:Math.floor(local/this.columns)*this.cell};}
    const gl=this.gl;
    if(!this.pages[tile.page]){const texture=gl.createTexture();if(!texture)throw Error('Unable to allocate an emoji atlas page');gl.activeTexture(gl.TEXTURE0+2+tile.page);gl.bindTexture(gl.TEXTURE_2D,texture);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,gl.LINEAR);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MAG_FILTER,gl.LINEAR);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_S,gl.CLAMP_TO_EDGE);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_T,gl.CLAMP_TO_EDGE);gl.texImage2D(gl.TEXTURE_2D,0,gl.ALPHA,ATLAS_SIZE,ATLAS_SIZE,0,gl.ALPHA,gl.UNSIGNED_BYTE,null);this.pages[tile.page]=texture;this.stats.bytes+=ATLAS_SIZE*ATLAS_SIZE;}
    // Coverage alone shares the text tint and opacity. Transparent gutters
    // isolate neighboring masks under bilinear filtering.
    const upload=new Uint8Array(this.cell*this.cell);
    for(let y=0;y<size;y++)upload.set(pixels.subarray(y*size,(y+1)*size),(y+2)*this.cell+2);
    gl.activeTexture(gl.TEXTURE0+2+tile.page);gl.bindTexture(gl.TEXTURE_2D,this.pages[tile.page]);gl.pixelStorei(gl.UNPACK_ALIGNMENT,1);gl.texSubImage2D(gl.TEXTURE_2D,0,tile.x,tile.y,this.cell,this.cell,gl.ALPHA,gl.UNSIGNED_BYTE,upload);gl.pixelStorei(gl.UNPACK_ALIGNMENT,4);
    if(gl.getError()!==gl.NO_ERROR)throw Error('GPU rejected the emoji atlas tile');
    this.entries.set(id,tile);this.stats.misses++;return tile;
  }
  dispose(){for(const page of this.pages)this.gl.deleteTexture(page);this.pages=[];this.entries.clear();this.stats.bytes=0;}
}
function cacheGlyphExact(vertices,offset,scaleX=1,scaleY=1){
  let left=Infinity,top=Infinity,right=-Infinity,bottom=-Infinity;
  for(let i=0;i<4;i++){left=Math.min(left,vertices[offset+i*16]*scaleX);right=Math.max(right,vertices[offset+i*16]*scaleX);top=Math.min(top,vertices[offset+i*16+1]*scaleY);bottom=Math.max(bottom,vertices[offset+i*16+1]*scaleY);}
  const corners=new Set();for(let i=0;i<4;i++){const x=vertices[offset+i*16]*scaleX,y=vertices[offset+i*16+1]*scaleY;if((x!==left&&x!==right)||(y!==top&&y!==bottom))return null;corners.add(`${x},${y}`);}if(corners.size!==4)return null;
  const x=Math.floor(left)-1,y=Math.floor(top)-1,width=Math.ceil(right)-x+1,height=Math.ceil(bottom)-y+1;
  if(width>ATLAS_SIZE||height>ATLAS_SIZE||width<=0||height<=0)return null;
  const key=[];for(let i=0;i<4;i++){const v=offset+i*16;key.push(vertices[v]*scaleX-x,vertices[v+1]*scaleY-y,vertices[v+2],vertices[v+3],...vertices.subarray(v+8,v+16));}
  return {key:key.join(','),x,y,width,height,offset};
}
function cacheGlyph(vertices,offset,scaleX=1,scaleY=1,sampling=2,retained=false,declaredEm=0,guard=2){
  if(vertices[offset+14]<0)return null;
  if(!sampling)return cacheGlyphExact(vertices,offset,scaleX,scaleY);
  const q=vertices.subarray(offset,offset+64),du=q[18]-q[2],dv=q[35]-q[3];
  for(let i=1;i<4;i++)for(let j=4;j<16;j++)if(q[i*16+j]!==q[j])return null;
  if(!Number.isFinite(du)||!Number.isFinite(dv)||Math.abs(du)<1e-8||Math.abs(dv)<1e-8||q[8]<=0||q[9]<=0)return null;
  if(retained&&(q[16]<=q[0]||q[33]<=q[1]))return null;
  // Retained font strips are uniformly scaled in logical space. Their Y span
  // stays local; X may be a long accumulated pen and loses f32 subtraction
  // precision. Use that local span for both axes to avoid duplicate cache sizes.
  const emY=declaredEm||Math.abs((q[33]-q[1])/dv);
  const sx=Math.round((retained?emY*scaleX:Math.abs((q[16]-q[0])*scaleX/du))*256)/256,sy=Math.round((retained?emY*scaleY:Math.abs((q[33]-q[1])*scaleY/dv))*256)/256;
  if(sx<=0||sy<=0||q[17]!==q[1]||q[32]!==q[0])return null;
  const x0=-q[10]/q[8],y1=(q[15]+1-q[11])/q[9],inkWidth=(q[14]+1)/q[8],inkHeight=(q[15]+1)/q[9];
  // Glyph quads include logical-space ink padding. At large viewport/DPR
  // scales it can exceed a fixed destination-pixel guard and sample the next
  // cache tile. Reserve the complete quad footprint plus bilinear/snap support.
  const mx=.5+(retained?.5*sampling*sx/(emY*scaleX):0),my=.5+(retained?.5*sampling*sy/(emY*scaleY):0);
  let pad=guard*sampling;
  for(let i=0;i<4;i++){
    const u=q[i*16+2],v=q[i*16+3];
    pad=Math.max(pad,(x0-u)*sx*sampling+mx,(u-x0-inkWidth)*sx*sampling+mx,(v-y1)*sy*sampling+my,(y1-inkHeight-v)*sy*sampling+my);
  }
  pad=Math.ceil(pad);
  const width=Math.ceil(inkWidth*sx*sampling+2*pad),height=Math.ceil(inkHeight*sy*sampling+2*pad);
  if(!Number.isFinite(width)||!Number.isFinite(height)||width>ATLAS_SIZE||height>ATLAS_SIZE||width<=0||height<=0)return null;
  return {key:[sx,sy,pad,...q.subarray(8,16)].join(','),width,height,offset,sx,sy,x0,y1,pad,sampling};
}
function appendRun(runs,kind,first,count,groups,view,source){const n=runs.length;if(n&&runs[n-3]===kind&&runs[n-2]+runs[n-1]===first&&groups.at(-2)===view&&groups.at(-1)+(kind===2?runs[n-1]/6*4:runs[n-1])===source)runs[n-1]+=count;else{runs.push(kind,first,count);groups.push(view,source);}}
export class SceneRenderer {
  constructor(gl,{width=1280,height=800,linearLight=false,atlasScale=2,stableTextQuads=false}={}){
    if(!Number.isFinite(width)||!Number.isFinite(height)||width<=0||height<=0)throw Error('Invalid presentation dimensions');
    const floatTexture=gl.getExtension('OES_texture_float'),halfTexture=floatTexture?null:gl.getExtension('OES_texture_half_float');
    if(!floatTexture&&!halfTexture)throw Error('Analytic font rendering requires floating point textures');
    this.curveTextureType=floatTexture?gl.FLOAT:halfTexture.HALF_FLOAT_OES;
    if(!gl.getExtension('OES_standard_derivatives'))throw Error('Analytic font rendering requires shader derivatives');
    if(!gl.getShaderPrecisionFormat(gl.FRAGMENT_SHADER,gl.HIGH_FLOAT)?.precision)throw Error('Analytic font rendering requires high precision fragment math');
    if(![0,2,3].includes(atlasScale))throw Error('Choose exact reference (0), 2x or 3x text sampling');this.atlasScale=atlasScale;
    this.stableTextQuads=!!stableTextQuads;this.linearLight=!!linearLight;this.gl=gl;this.layers=new Set();this.lost=false;this.font=null;this.activeAttributes=new Set();
    this.transform=new Float32Array([2/width,0,0,0,-2/height,0,-1,1,1]);
    const tintExpression=this.linearLight?'decodeSrgb(color.rgb)':'color.rgb',decode=this.linearLight?DECODE_SRGB:'';
    this.geometry=program(gl,'attribute vec2 position;attribute vec4 color;uniform mat3 transform;varying mediump vec4 tint;'+decode+'void main(){vec3 p=transform*vec3(position,1.0);gl_Position=vec4(p.xy,0.0,1.0);tint=vec4('+tintExpression+'*color.a,color.a);}','precision mediump float;varying mediump vec4 tint;void main(){gl_FragColor=tint;}');
    this.text=program(gl,slugVertex,slugFragment);
    this.geometryAttributes=[attribute(gl,this.geometry,'position'),attribute(gl,this.geometry,'color')];
    this.textAttributes=['position','renderCoord','color','bandTransform','glyph'].map(name=>attribute(gl,this.text,name));
    this.geometryTransform=required(gl,this.geometry,'transform');
    this.textUniforms=Object.fromEntries(['transform','curveTexture','bandTexture','curveSize','bandSize','linearTint','coverageScale','emojiPage0','emojiPage1','emojiPage2','emojiPage3'].map(name=>[name,required(gl,this.text,name)]));
    this.indices=gl.createBuffer();if(!this.indices)throw Error('Unable to allocate glyph indices');this.indexGlyphs=0;
    const snapDeclarations=this.stableTextQuads?'uniform vec2 snapViewport;uniform mat2 snapUv;':'',snapVertex=this.stableTextQuads?'if(snapViewport.x>0.0){vec2 pixel=(p.xy+1.0)*snapViewport*0.5;vec2 snapped=ceil(pixel-0.5);texcoord+=snapUv*(snapped-pixel);p.xy=snapped*2.0/snapViewport-1.0;}':'';
    this.cacheProgram=program(gl,'attribute vec2 position;attribute vec2 uv;attribute vec4 color;uniform mat3 transform;'+snapDeclarations+'varying highp vec2 texcoord;varying mediump vec4 tint;'+decode+'void main(){vec3 p=transform*vec3(position,1.0);texcoord=uv;'+snapVertex+'gl_Position=vec4(p.xy,0.0,1.0);tint=vec4('+tintExpression+'*color.a,color.a);}','precision mediump float;uniform sampler2D atlas;varying highp vec2 texcoord;varying mediump vec4 tint;void main(){gl_FragColor=tint*texture2D(atlas,texcoord);}');
    this.cacheAttributes=['position','uv','color'].map(name=>attribute(gl,this.cacheProgram,name));this.cacheTransform=required(gl,this.cacheProgram,'transform');this.cacheSampler=required(gl,this.cacheProgram,'atlas');if(this.stableTextQuads){this.cacheSnapViewport=required(gl,this.cacheProgram,'snapViewport');this.cacheSnapUv=required(gl,this.cacheProgram,'snapUv');}
    this.atlas=gl.createTexture();this.atlasFramebuffer=gl.createFramebuffer();this.scratch=gl.createBuffer();if(!this.atlas||!this.atlasFramebuffer||!this.scratch)throw Error('Unable to allocate the bounded glyph cache');
    gl.bindTexture(gl.TEXTURE_2D,this.atlas);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,atlasScale?gl.LINEAR:gl.NEAREST);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MAG_FILTER,atlasScale?gl.LINEAR:gl.NEAREST);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_S,gl.CLAMP_TO_EDGE);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_T,gl.CLAMP_TO_EDGE);gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA,ATLAS_SIZE,ATLAS_SIZE,0,gl.RGBA,gl.UNSIGNED_BYTE,null);gl.bindFramebuffer(gl.FRAMEBUFFER,this.atlasFramebuffer);gl.framebufferTexture2D(gl.FRAMEBUFFER,gl.COLOR_ATTACHMENT0,gl.TEXTURE_2D,this.atlas,0);if(gl.checkFramebufferStatus(gl.FRAMEBUFFER)!==gl.FRAMEBUFFER_COMPLETE)throw Error('Glyph cache framebuffer is unavailable');gl.bindFramebuffer(gl.FRAMEBUFFER,null);
    this.width=width;this.height=height;this.logicalWidth=width;this.logicalHeight=height;this.scaleX=1;this.scaleY=1;
    if(this.linearLight){
    this.linearTexture=gl.createTexture();this.linearFramebuffer=gl.createFramebuffer();this.resolveBuffer=gl.createBuffer();if(!this.linearTexture||!this.linearFramebuffer||!this.resolveBuffer)throw Error('Unable to allocate the linear presentation target');
    gl.bindTexture(gl.TEXTURE_2D,this.linearTexture);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,gl.NEAREST);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MAG_FILTER,gl.NEAREST);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_S,gl.CLAMP_TO_EDGE);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_T,gl.CLAMP_TO_EDGE);gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA,width,height,0,gl.RGBA,gl.UNSIGNED_BYTE,null);gl.bindFramebuffer(gl.FRAMEBUFFER,this.linearFramebuffer);gl.framebufferTexture2D(gl.FRAMEBUFFER,gl.COLOR_ATTACHMENT0,gl.TEXTURE_2D,this.linearTexture,0);if(gl.checkFramebufferStatus(gl.FRAMEBUFFER)!==gl.FRAMEBUFFER_COMPLETE)throw Error('Linear presentation framebuffer is unavailable');gl.bindFramebuffer(gl.FRAMEBUFFER,null);
    // The linear render target is RGBA8, so a 256-entry table maps every
    // possible stored channel exactly to its piecewise sRGB-encoded output byte.
    this.encodeTexture=gl.createTexture();if(!this.encodeTexture)throw Error('Unable to allocate the presentation encoding table');
    const encode=new Uint8Array(256*4);for(let i=0;i<256;i++){const value=Math.round(linearToSrgb(i/255)*255);encode.set([value,value,value,255],i*4);}
    gl.activeTexture(gl.TEXTURE4);gl.bindTexture(gl.TEXTURE_2D,this.encodeTexture);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,gl.NEAREST);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MAG_FILTER,gl.NEAREST);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_S,gl.CLAMP_TO_EDGE);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_T,gl.CLAMP_TO_EDGE);gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA,256,1,0,gl.RGBA,gl.UNSIGNED_BYTE,encode);
    this.resolveProgram=program(gl,'attribute vec2 position;varying highp vec2 uv;void main(){gl_Position=vec4(position,0.0,1.0);uv=position*0.5+0.5;}','precision highp float;uniform sampler2D scene;uniform sampler2D encodeTexture;varying highp vec2 uv;float encodeChannel(float c){return texture2D(encodeTexture,vec2((c*255.0+0.5)/256.0,0.5)).r;}void main(){vec4 c=texture2D(scene,uv);gl_FragColor=vec4(encodeChannel(c.r),encodeChannel(c.g),encodeChannel(c.b),c.a);}');this.resolveAttribute=attribute(gl,this.resolveProgram,'position');this.resolveSampler=required(gl,this.resolveProgram,'scene');this.encodeSampler=required(gl,this.resolveProgram,'encodeTexture');gl.bindBuffer(gl.ARRAY_BUFFER,this.resolveBuffer);gl.bufferData(gl.ARRAY_BUFFER,new Float32Array([-1,-1,3,-1,-1,3]),gl.STATIC_DRAW);
    }
    this.cache=new Map();this.cacheX=0;this.cacheY=0;this.cacheRow=0;this.cacheGeneration=1;this.cacheStats={hits:0,misses:0,fallbacks:0,resets:0,bytes:ATLAS_SIZE*ATLAS_SIZE*4};
    gl.enable(gl.BLEND);gl.blendFuncSeparate(gl.ONE,gl.ONE_MINUS_SRC_ALPHA,gl.ONE,gl.ONE_MINUS_SRC_ALPHA);
  }
  assertReady(){if(this.lost||this.gl.isContextLost())throw Error('Graphics context lost. Reload to reconnect.');}
  createModelLayer(){this.assertReady();if(this.modelLayer)throw Error('Only one retained model overlay is supported');return this.modelLayer=new ModelLayer(this);}
  createWorldLayer(){return new WorldLayer(this);}
  createLayer(){this.assertReady();const layer=new SceneLayer(this);this.layers.add(layer);return layer;}
  setFont(packet){
    this.assertReady();if(this.font)throw Error('A presentation context already owns its font resource');
    const gl=this.gl,limit=gl.getParameter(gl.MAX_TEXTURE_SIZE);
    const dimensions=(w,h)=>Number.isInteger(w)&&Number.isInteger(h)&&w>0&&h>0&&w<=limit&&h<=limit;
    if(!packet||!dimensions(packet.curveWidth,packet.curveHeight)||!dimensions(packet.bandWidth,packet.bandHeight))throw Error('Invalid font texture dimensions');
    floats(packet.curves,4,'font curves');
    if(packet.curves.length!==packet.curveWidth*packet.curveHeight*4||!(packet.bands instanceof Uint8Array)||packet.bands.length!==packet.bandWidth*packet.bandHeight*4)throw Error('Invalid font texture payload');
    const texture=(unit,width,height,type,data)=>{const t=gl.createTexture();if(!t)throw Error('Unable to allocate a font texture');gl.activeTexture(gl.TEXTURE0+unit);gl.bindTexture(gl.TEXTURE_2D,t);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,gl.NEAREST);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MAG_FILTER,gl.NEAREST);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_S,gl.CLAMP_TO_EDGE);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_T,gl.CLAMP_TO_EDGE);gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA,width,height,0,gl.RGBA,type,data);return t;};
    if(packet.emojiRaster!==undefined&&typeof packet.emojiRaster!=='function')throw Error('Invalid emoji raster provider');
    let curves,bands;
    try{curves=texture(0,packet.curveWidth,packet.curveHeight,this.curveTextureType,this.curveTextureType===gl.FLOAT?packet.curves:halfFloats(packet.curves));bands=texture(1,packet.bandWidth,packet.bandHeight,gl.UNSIGNED_BYTE,packet.bands);if(gl.getError()!==gl.NO_ERROR)throw Error('GPU rejected the analytic font resource');this.font={curves,bands,curveSize:[packet.curveWidth,packet.curveHeight],bandSize:[packet.bandWidth,packet.bandHeight]};}
    catch(error){if(curves)gl.deleteTexture(curves);if(bands)gl.deleteTexture(bands);throw error;}
    if(packet.emojiRaster)this.emoji=new EmojiAtlas(gl,packet.emojiRaster,packet.emojiTileSize??64);
  }
  useAttributes(values){const wanted=new Set(values);for(const old of this.activeAttributes)if(!wanted.has(old))this.gl.disableVertexAttribArray(old);for(const value of wanted)if(!this.activeAttributes.has(value))this.gl.enableVertexAttribArray(value);this.activeAttributes=wanted;}
  ensureIndices(glyphs){
    if(glyphs<=this.indexGlyphs)return;
    const indices=new Uint16Array(glyphs*6);for(let i=0;i<glyphs;i++){const v=i*4;indices.set([v,v+1,v+2,v+2,v+1,v+3],i*6);}
    this.gl.bindBuffer(this.gl.ELEMENT_ARRAY_BUFFER,this.indices);this.gl.bufferData(this.gl.ELEMENT_ARRAY_BUFFER,indices,this.gl.STATIC_DRAW);this.indexGlyphs=glyphs;
  }
  allocateGlyph(glyph){
    if(this.cache.size>=MAX_CACHE_ENTRIES)return null;
    if(this.cacheX+glyph.width>ATLAS_SIZE){this.cacheX=0;this.cacheY+=this.cacheRow;this.cacheRow=0;}
    if(this.cacheY+glyph.height>ATLAS_SIZE)return null;
    const tile={x:this.cacheX,y:this.cacheY,width:glyph.width,height:glyph.height};this.cacheX+=glyph.width;this.cacheRow=Math.max(this.cacheRow,glyph.height);return tile;
  }
  bindText(buffer,transform=this.transform,coverageScale=1){
    const gl=this.gl,u=this.textUniforms,f=this.font;if(!f)throw Error('The verified font resource has not arrived');
    gl.useProgram(this.text);gl.uniformMatrix3fv(u.transform,false,transform);gl.uniform1f(u.linearTint,this.linearLight?1:0);gl.uniform1f(u.coverageScale,coverageScale);gl.uniform1i(u.curveTexture,0);gl.uniform1i(u.bandTexture,1);gl.uniform2fv(u.curveSize,f.curveSize);gl.uniform2fv(u.bandSize,f.bandSize);gl.activeTexture(gl.TEXTURE0);gl.bindTexture(gl.TEXTURE_2D,f.curves);gl.activeTexture(gl.TEXTURE1);gl.bindTexture(gl.TEXTURE_2D,f.bands);for(let page=0;page<4;page++){gl.uniform1i(u[`emojiPage${page}`],2+page);gl.activeTexture(gl.TEXTURE0+2+page);gl.bindTexture(gl.TEXTURE_2D,this.emoji?.pages[page]||f.bands);}this.useAttributes(this.textAttributes);gl.bindBuffer(gl.ARRAY_BUFFER,buffer);for(const [j,size,offset] of [[0,2,0],[1,2,8],[2,4,16],[3,4,32],[4,4,48]])gl.vertexAttribPointer(this.textAttributes[j],size,gl.FLOAT,false,64,offset);gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER,this.indices);
  }
  drawTextRange(layer,first,count,transform,paint){
    const gl=this.gl,vertices=layer.glyphVertices;
    const bind=buffer=>{this.bindText(buffer,transform);if(paint){const a=this.textAttributes[2];gl.disableVertexAttribArray(a);this.activeAttributes.delete(a);gl.vertexAttrib4fv(a,paint);}};
    for(let vertex=first,end=first+count;vertex<end;){
      if(vertices[vertex*16+14]>=0){const start=vertex;do{vertex+=4;}while(vertex<end&&vertices[vertex*16+14]>=0);bind(layer.text);gl.drawElements(gl.TRIANGLES,(vertex-start)/4*6,gl.UNSIGNED_SHORT,start/4*12);continue;}
      if(!this.emoji)throw Error('The verified emoji resource has not arrived');
      const tile=this.emoji.get(vertices[vertex*16+12]),q=vertices.slice(vertex*16,vertex*16+64),span=(this.emoji.tileSize-1)/ATLAS_SIZE;
      for(let i=0;i<4;i++){const o=i*16;q[o+8]=span;q[o+9]=span;q[o+12]=(tile.x+2+.5)/ATLAS_SIZE;q[o+13]=(tile.y+2+.5)/ATLAS_SIZE;q[o+15]=tile.page;}
      gl.bindBuffer(gl.ARRAY_BUFFER,this.scratch);gl.bufferData(gl.ARRAY_BUFFER,q,gl.STREAM_DRAW);bind(this.scratch);gl.drawElements(gl.TRIANGLES,6,gl.UNSIGNED_SHORT,0);vertex+=4;
    }
  }
  rasterGlyph(layer,glyph,tile){
    const gl=this.gl,vertices=layer.glyphVertices.slice(glyph.offset,glyph.offset+64);for(let i=0;i<4;i++){
      vertices.fill(1,i*16+4,i*16+8);
      if(glyph.sampling){const x=(i%2)*tile.width,y=Math.floor(i/2)*tile.height;vertices[i*16]=tile.x+x;vertices[i*16+1]=tile.y+y;vertices[i*16+2]=glyph.x0+(x-glyph.pad)/(glyph.sx*glyph.sampling);vertices[i*16+3]=glyph.y1-(y-glyph.pad)/(glyph.sy*glyph.sampling);}
    }
    gl.bindBuffer(gl.ARRAY_BUFFER,this.scratch);gl.bufferData(gl.ARRAY_BUFFER,vertices,gl.STREAM_DRAW);
    const transform=glyph.sampling?new Float32Array([2/ATLAS_SIZE,0,0,0,-2/ATLAS_SIZE,0,-1,1,1]):new Float32Array([2*this.scaleX/ATLAS_SIZE,0,0,0,-2*this.scaleY/ATLAS_SIZE,0,2*(tile.x-glyph.x)/ATLAS_SIZE-1,1-2*(tile.y-glyph.y)/ATLAS_SIZE,1]);
    this.bindText(this.scratch,transform,glyph.sampling||1);gl.scissor(tile.x,ATLAS_SIZE-tile.y-tile.height,tile.width,tile.height);gl.clear(gl.COLOR_BUFFER_BIT);gl.disable(gl.BLEND);gl.drawElements(gl.TRIANGLES,6,gl.UNSIGNED_SHORT,0);gl.enable(gl.BLEND);
  }
  prepare(layers){
    this.assertReady();if(layers.every(layer=>layer.preparedGeneration===this.cacheGeneration))return;
    const gl=this.gl,requests=[];for(const layer of layers){if(layer.preparedGeneration===this.cacheGeneration)continue;for(let i=0;i<layer.draws.length;i+=3){if(layer.draws[i]!==1)continue;const em=layer.textStyles[i/3]||0;for(let vertex=layer.draws[i+1];vertex<layer.draws[i+1]+layer.draws[i+2];vertex+=4){const glyph=this.atlasScale===0&&layer.textViews.length?null:cacheGlyph(layer.glyphVertices,vertex*16,this.scaleX,this.scaleY,this.atlasScale,this.stableTextQuads&&!!layer.textViews.length,em,this.stableTextQuads?3:2);if(glyph)requests.push(glyph);}}}

    // Predict shelf use before invalidating any UVs. Reset at most once, before drawing.
    let x=this.cacheX,y=this.cacheY,row=this.cacheRow,full=false;const unseen=new Set();for(const glyph of requests){if(this.cache.has(glyph.key)||unseen.has(glyph.key))continue;unseen.add(glyph.key);if(this.cache.size+unseen.size>MAX_CACHE_ENTRIES){full=true;break;}if(x+glyph.width>ATLAS_SIZE){x=0;y+=row;row=0;}if(y+glyph.height>ATLAS_SIZE){full=true;break;}x+=glyph.width;row=Math.max(row,glyph.height);}
    if(full){this.cache.clear();this.cacheX=0;this.cacheY=0;this.cacheRow=0;this.cacheGeneration++;this.cacheStats.resets++;}
    let bound=false;const previousViewport=gl.getParameter(gl.VIEWPORT),previousFramebuffer=gl.getParameter(gl.FRAMEBUFFER_BINDING);
    try{for(const layer of layers){if(layer.preparedGeneration===this.cacheGeneration)continue;const runs=[],cached=[],groups=[];
      for(let i=0;i<layer.draws.length;i+=3){const kind=layer.draws[i],first=layer.draws[i+1],count=layer.draws[i+2];if(kind===0){appendRun(runs,kind,first,count,groups,i/3,first);continue;}
        for(let vertex=first;vertex<first+count;vertex+=4){const glyph=this.atlasScale===0&&layer.textViews.length?null:cacheGlyph(layer.glyphVertices,vertex*16,this.scaleX,this.scaleY,this.atlasScale,this.stableTextQuads&&!!layer.textViews.length,layer.textStyles[i/3]||0,this.stableTextQuads?3:2);let tile=glyph&&this.cache.get(glyph.key);
          if(tile)this.cacheStats.hits++;
          else if(glyph){tile=this.allocateGlyph(glyph);if(tile){if(!bound){bound=true;gl.bindFramebuffer(gl.FRAMEBUFFER,this.atlasFramebuffer);gl.viewport(0,0,ATLAS_SIZE,ATLAS_SIZE);gl.enable(gl.SCISSOR_TEST);gl.clearColor(0,0,0,0);}this.rasterGlyph(layer,glyph,tile);this.cache.set(glyph.key,tile);this.cacheStats.misses++;}}
          if(!tile){appendRun(runs,1,vertex,4,groups,i/3,vertex);if(layer.glyphVertices[vertex*16+14]>=0)this.cacheStats.fallbacks++;continue;}
          const color=layer.glyphVertices.subarray(vertex*16+4,vertex*16+8),start=cached.length/8;
          const points=glyph.sampling?[0,1,3,2].map(i=>{const q=vertex*16+i*16;return [layer.glyphVertices[q]*this.scaleX,layer.glyphVertices[q+1]*this.scaleY,(tile.x+glyph.pad+(layer.glyphVertices[q+2]-glyph.x0)*glyph.sx*glyph.sampling)/ATLAS_SIZE,1-(tile.y+glyph.pad+(glyph.y1-layer.glyphVertices[q+3])*glyph.sy*glyph.sampling)/ATLAS_SIZE];}):[[glyph.x,glyph.y,tile.x/ATLAS_SIZE,1-tile.y/ATLAS_SIZE],[glyph.x+tile.width,glyph.y,(tile.x+tile.width)/ATLAS_SIZE,1-tile.y/ATLAS_SIZE],[glyph.x+tile.width,glyph.y+tile.height,(tile.x+tile.width)/ATLAS_SIZE,1-(tile.y+tile.height)/ATLAS_SIZE],[glyph.x,glyph.y+tile.height,tile.x/ATLAS_SIZE,1-(tile.y+tile.height)/ATLAS_SIZE]];
          for(const corner of [0,1,2,0,2,3]){const [x,y,u,v]=points[corner];cached.push(x/this.scaleX,y/this.scaleY,u,v,...color);}appendRun(runs,2,start,6,groups,i/3,vertex);
        }
      }
      gl.bindBuffer(gl.ARRAY_BUFFER,layer.cached);gl.bufferData(gl.ARRAY_BUFFER,new Float32Array(cached),gl.STATIC_DRAW);layer.preparedDraws=new Uint32Array(runs);layer.preparedGroups=groups;layer.preparedGeneration=this.cacheGeneration;
    }}finally{if(bound){gl.disable(gl.SCISSOR_TEST);gl.bindFramebuffer(gl.FRAMEBUFFER,previousFramebuffer);gl.viewport(...previousViewport);gl.enable(gl.BLEND);gl.blendFuncSeparate(gl.ONE,gl.ONE_MINUS_SRC_ALPHA,gl.ONE,gl.ONE_MINUS_SRC_ALPHA);}}
  }
  setLogicalSize(width,height){
    this.assertReady();
    if(!Number.isFinite(width)||!Number.isFinite(height)||width<1||height<1||width>8192||height>8192)throw Error('Invalid logical presentation size');
    if(this.logicalWidth===width&&this.logicalHeight===height)return false;
    this.logicalWidth=width;this.logicalHeight=height;this.scaleX=this.width/width;this.scaleY=this.height/height;
    this.transform.set([2/width,0,0,0,-2/height,0,-1,1,1]);
    this.cache.clear();this.cacheX=0;this.cacheY=0;this.cacheRow=0;this.cacheGeneration++;this.cacheStats.resets++;return true;
  }
  resize(width,height){
    this.assertReady();const gl=this.gl,limit=gl.getParameter(gl.MAX_TEXTURE_SIZE);
    if(!Number.isInteger(width)||!Number.isInteger(height)||width<1||height<1||width>limit||height>limit)throw Error('Invalid physical presentation size');
    if(this.width===width&&this.height===height)return false;
    this.modelLayer?.resizeDepth(width,height);
    if(this.linearLight){gl.activeTexture(gl.TEXTURE3);gl.bindTexture(gl.TEXTURE_2D,this.linearTexture);gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA,width,height,0,gl.RGBA,gl.UNSIGNED_BYTE,null);
    if(gl.getError()!==gl.NO_ERROR)throw Error('Unable to resize the linear presentation target');}
    this.width=width;this.height=height;this.scaleX=width/this.logicalWidth;this.scaleY=height/this.logicalHeight;
    this.cache.clear();this.cacheX=0;this.cacheY=0;this.cacheRow=0;this.cacheGeneration++;this.cacheStats.resets++;return true;
  }
  fitCanvas(canvas,dpr=globalThis.devicePixelRatio||1){
    const bounds=canvas.getBoundingClientRect(),limit=Math.min(4096,this.gl.getParameter(this.gl.MAX_TEXTURE_SIZE));
    if(!bounds.width||!bounds.height)return false;
    const ratio=Math.min(Number.isFinite(dpr)&&dpr>0?dpr:1,limit/bounds.width,limit/bounds.height),width=Math.max(1,Math.round(bounds.width*ratio)),height=Math.max(1,Math.round(bounds.height*ratio));
    if(canvas.width!==width)canvas.width=width;if(canvas.height!==height)canvas.height=height;
    canvas.dataset.presentationPixels=`${width}x${height}`;canvas.dataset.presentationDpr=String(ratio);
    return this.resize(width,height);
  }
  beginFrame(background=[16/255,28/255,41/255,1]){
    this.assertReady();const gl=this.gl;gl.bindFramebuffer(gl.FRAMEBUFFER,this.linearLight?this.linearFramebuffer:null);gl.viewport(0,0,this.width,this.height);const color=this.linearLight?background.slice(0,3).map(srgbToLinear):background;gl.clearColor(color[0]*background[3],color[1]*background[3],color[2]*background[3],background[3]);gl.clear(gl.COLOR_BUFFER_BIT);gl.enable(gl.BLEND);gl.blendFuncSeparate(gl.ONE,gl.ONE_MINUS_SRC_ALPHA,gl.ONE,gl.ONE_MINUS_SRC_ALPHA);
  }
  endFrame(){
    this.assertReady();if(!this.linearLight)return;const gl=this.gl;gl.bindFramebuffer(gl.FRAMEBUFFER,null);gl.viewport(0,0,this.width,this.height);gl.disable(gl.BLEND);gl.useProgram(this.resolveProgram);gl.uniform1i(this.resolveSampler,3);gl.uniform1i(this.encodeSampler,4);gl.activeTexture(gl.TEXTURE4);gl.bindTexture(gl.TEXTURE_2D,this.encodeTexture);gl.activeTexture(gl.TEXTURE3);gl.bindTexture(gl.TEXTURE_2D,this.linearTexture);this.useAttributes([this.resolveAttribute]);gl.bindBuffer(gl.ARRAY_BUFFER,this.resolveBuffer);gl.vertexAttribPointer(this.resolveAttribute,2,gl.FLOAT,false,8,0);gl.drawArrays(gl.TRIANGLES,0,3);gl.enable(gl.BLEND);
  }
  probe(layers){
    this.assertReady();this.prepare(layers);const gl=this.gl,count=this.width*this.height*4;
    const cachedLinear=new Uint8Array(count),cachedEncoded=new Uint8Array(count),scratch=new Uint8Array(count);
    const read=buffer=>gl.readPixels(0,0,this.width,this.height,gl.RGBA,gl.UNSIGNED_BYTE,buffer);
    const compare=(a,b)=>{let maxDifference=0,changedPixels=0,aboveFivePixels=0,totalDifference=0;for(let i=0;i<a.length;i+=4){let changed=false,aboveFive=false;for(let j=0;j<3;j++){const difference=Math.abs(a[i+j]-b[i+j]);maxDifference=Math.max(maxDifference,difference);totalDifference+=difference;changed||=difference!==0;aboveFive||=difference>5;}changedPixels+=Number(changed);aboveFivePixels+=Number(aboveFive);}return {maxDifference,changedPixels,aboveFivePixels,meanDifference:totalDifference/(a.length/4*3)};};
    const generations=layers.map(layer=>layer.preparedGeneration);let gammaLayer;
    try{
      this.beginFrame();for(const layer of layers)layer.draw();read(cachedLinear);this.endFrame();read(cachedEncoded);
      for(const layer of layers)layer.preparedGeneration=0;
      this.beginFrame();for(const layer of layers)layer.draw();read(scratch);const linear=compare(cachedLinear,scratch);this.endFrame();read(scratch);const encoded=compare(cachedEncoded,scratch);
      for(let i=0;i<layers.length;i++)layers[i].preparedGeneration=generations[i];
      gammaLayer=this.createLayer();const vertices=[];for(const [x,y] of [[0,0],[this.logicalWidth,0],[0,this.logicalHeight],[0,this.logicalHeight],[this.logicalWidth,0],[this.logicalWidth,this.logicalHeight]])vertices.push(x,y,1,1,1,0.5);
      gammaLayer.setFrame({vertices:new Float32Array(vertices)});this.beginFrame([0,0,0,1]);gammaLayer.draw();this.endFrame();const gammaPixel=new Uint8Array(4);gl.readPixels(Math.floor(this.width/2),Math.floor(this.height/2),1,1,gl.RGBA,gl.UNSIGNED_BYTE,gammaPixel);
      const expected=this.linearLight?188:128,gamma={expected,actual:[...gammaPixel],passed:[...gammaPixel.subarray(0,3)].every(value=>Math.abs(value-expected)<=2)};
      if(gl.getError()!==gl.NO_ERROR)throw Error('GPU font probe failed');
      return {mode:this.linearLight?'linear-light-srgb':'authored-srgb',alpha:'premultiplied',pixels:this.width*this.height,glyphs:layers.reduce((n,layer)=>n+layer.glyphVertices.length/64,0),linear,encoded,gamma,cache:{...this.cacheStats},passed:linear.maxDifference<=2&&gamma.passed};
    }finally{
      for(let i=0;i<layers.length;i++)layers[i].preparedGeneration=generations[i];gammaLayer?.dispose();this.beginFrame();for(const layer of layers)layer.draw();this.endFrame();
    }
  }
  contextLost(){if(this.modelLayer)this.modelLayer.invalid=true;this.lost=true;this.font=null;if(this.emoji){this.emoji.pages=[];this.emoji.entries.clear();this.emoji.stats.bytes=0;}this.activeAttributes.clear();for(const layer of this.layers)layer.invalid=true;}
  dispose(){
    const gl=this.gl;this.modelLayer?.dispose();for(const layer of [...this.layers])layer.dispose();
    if(this.font){gl.deleteTexture(this.font.curves);gl.deleteTexture(this.font.bands);}this.emoji?.dispose();gl.deleteBuffer(this.indices);gl.deleteBuffer(this.scratch);gl.deleteTexture(this.atlas);gl.deleteFramebuffer(this.atlasFramebuffer);if(this.linearLight){gl.deleteTexture(this.encodeTexture);gl.deleteTexture(this.linearTexture);gl.deleteFramebuffer(this.linearFramebuffer);gl.deleteBuffer(this.resolveBuffer);gl.deleteProgram(this.resolveProgram);}gl.deleteProgram(this.cacheProgram);gl.deleteProgram(this.geometry);gl.deleteProgram(this.text);this.contextLost();
  }
}
class SceneLayer {
  constructor(owner){this.owner=owner;const gl=owner.gl;this.geometry=gl.createBuffer();this.text=gl.createBuffer();this.cached=gl.createBuffer();this.glyphVertices=new Float32Array();this.textViews=new Float32Array();this.textStyles=new Float32Array();this.paints=new Float32Array();this.preparedGroups=[];this.preparedGeneration=0;this.preparedDraws=null;if(!this.geometry||!this.text||!this.cached)throw Error('Unable to allocate presentation buffers');this.draws=new Uint32Array();this.invalid=false;}
  setFrame({vertices,glyphVertices=new Float32Array(),draws,textStyles=new Float32Array(),textPaints=new Float32Array()}){
    const owner=this.owner;owner.assertReady();if(this.invalid)throw Error('Presentation layer is unavailable');
    floats(vertices,6,'geometry');floats(glyphVertices,16,'glyph vertices');
    if(glyphVertices.length/16>MAX_GLYPH_VERTICES||glyphVertices.length%64)throw Error('Invalid glyph quad count');
    if(draws===undefined){if(glyphVertices.length)throw Error('Text requires an ordered drawing plan');draws=vertices.length?new Uint32Array([0,0,vertices.length/6]):new Uint32Array();}
    if(!(draws instanceof Uint32Array)||draws.length%3||draws.length>65536)throw Error('Invalid drawing plan');
    for(let i=0;i<draws.length;i+=3){const kind=draws[i],first=draws[i+1],count=draws[i+2],stride=kind===0?3:4,limit=kind===0?vertices.length/6:glyphVertices.length/16;if(kind>1||first%stride||count%stride||first+count>limit)throw Error('Drawing plan exceeds its presentation buffer');}
    floats(textStyles,1,'text styles');if(textStyles.length>4096||(textStyles.length&&textStyles.length!==draws.length/3))throw Error('Text style dimensions');if(textStyles.some(v=>v<0||v>1000000))throw Error('Text style range');
    if(textStyles.length){const assigned=new Float32Array(glyphVertices.length/64);for(let i=0;i<draws.length;i+=3){const em=textStyles[i/3];if(draws[i]!==1||!em)continue;for(let q=draws[i+1]/4,end=q+draws[i+2]/4;q<end;q++){if(assigned[q]&&assigned[q]!==em)throw Error('Conflicting text style ranges');assigned[q]=em;}}}this.textStyles=textStyles;
    floats(textPaints,4,'scene paints');if(textPaints.length&&textPaints.length!==draws.length/3*4)throw Error('Paint dimensions');if(textPaints.some(v=>v<0||v>1))throw Error('Paint range');
    const gl=owner.gl;gl.bindBuffer(gl.ARRAY_BUFFER,this.geometry);gl.bufferData(gl.ARRAY_BUFFER,vertices,gl.STATIC_DRAW);gl.bindBuffer(gl.ARRAY_BUFFER,this.text);gl.bufferData(gl.ARRAY_BUFFER,glyphVertices,gl.STATIC_DRAW);owner.ensureIndices(glyphVertices.length/64);this.draws=draws;this.textViews=new Float32Array();this.glyphVertices=glyphVertices;this.preparedGeneration=0;this.preparedDraws=null;this.setPaints(textPaints);
  }
  setPaints(paints){
    floats(paints,4,'scene paints');if(paints.length&&paints.length!==this.draws.length/3*4)throw Error('Paint dimensions');if(paints.some(v=>v<0||v>1))throw Error('Paint range');this.paints=paints;
  }
  setTextViews(views){
    floats(views,8,'text viewport');
    if(views.length&&views.length!==this.draws.length/3*8)throw Error('Text viewport dimensions');
    for(let i=0;i<this.draws.length/3&&views.length;i++){const v=views.subarray(i*8,i*8+8);if(this.draws[i*3]===0&&v[0]===0&&v[1]===0)continue;const stride=this.draws[i*3]===0?3:4,start=this.draws[i*3+1],end=start+this.draws[i*3+2];if(!Number.isInteger(v[0])||!Number.isInteger(v[1])||v[0]%stride||v[1]%stride||v[0]<start||v[1]<0||v[0]>end||v[1]>end-v[0])throw Error('Culled text/geometry range');}
    if((this.owner.atlasScale===0||this.owner.stableTextQuads)&&!!views.length!==!!this.textViews.length)this.preparedGeneration=0;
    this.textViews=views;
  }
  draw(){
    const owner=this.owner;owner.assertReady();if(this.invalid)throw Error('Presentation layer is unavailable');const gl=owner.gl;
    let active=-1;
    const draws=this.preparedGeneration===owner.cacheGeneration?this.preparedDraws:this.draws;
    for(let i=0;i<draws.length;i+=3){const kind=draws[i];let first=draws[i+1],count=draws[i+2];if(!count)continue;
      let view,sourceVertex=0,sourceDraw=this.preparedGeneration===owner.cacheGeneration?this.preparedGroups[i/3*2]:i/3;
      if(kind===0&&this.textViews.length){const group=this.preparedGeneration===owner.cacheGeneration?this.preparedGroups[i/3*2]:i/3;if(this.textViews[group*8+1]>0){view=this.textViews.subarray(group*8,group*8+8);first=view[0];count=view[1];}}
      if(kind!==0&&this.textViews.length){const prepared=this.preparedGeneration===owner.cacheGeneration,group=prepared?this.preparedGroups[i/3*2]:i/3,source=prepared?this.preparedGroups[i/3*2+1]:first;sourceVertex=source;sourceDraw=group;view=this.textViews.subarray(group*8,group*8+8);const ratio=kind===2?1.5:1,end=Math.min(source+count/ratio,view[0]+view[1]),start=Math.max(source,view[0]);if(end<=start||view[6]<=view[4]||view[7]<=view[5])continue;first+=(start-source)*ratio;count=(end-start)*ratio;}

      if(active!==kind){
        active=kind;
        if(kind===0){gl.useProgram(owner.geometry);gl.uniformMatrix3fv(owner.geometryTransform,false,owner.transform);owner.useAttributes(owner.geometryAttributes);gl.bindBuffer(gl.ARRAY_BUFFER,this.geometry);gl.vertexAttribPointer(owner.geometryAttributes[0],2,gl.FLOAT,false,24,0);gl.vertexAttribPointer(owner.geometryAttributes[1],4,gl.FLOAT,false,24,8);}
        else if(kind===1)owner.bindText(this.text);
        else{gl.useProgram(owner.cacheProgram);gl.uniformMatrix3fv(owner.cacheTransform,false,owner.transform);gl.uniform1i(owner.cacheSampler,2);gl.activeTexture(gl.TEXTURE2);gl.bindTexture(gl.TEXTURE_2D,owner.atlas);owner.useAttributes(owner.cacheAttributes);gl.bindBuffer(gl.ARRAY_BUFFER,this.cached);gl.vertexAttribPointer(owner.cacheAttributes[0],2,gl.FLOAT,false,32,0);gl.vertexAttribPointer(owner.cacheAttributes[1],2,gl.FLOAT,false,32,8);gl.vertexAttribPointer(owner.cacheAttributes[2],4,gl.FLOAT,false,32,16);}
      }
      if(this.paints.length){const group=this.preparedGeneration===owner.cacheGeneration?this.preparedGroups[i/3*2]:i/3,attribute=kind===0?owner.geometryAttributes[1]:kind===1?owner.textAttributes[2]:owner.cacheAttributes[2];gl.disableVertexAttribArray(attribute);owner.activeAttributes.delete(attribute);gl.vertexAttrib4fv(attribute,this.paints.subarray(group*4,group*4+4));}
      let drawTransform=owner.transform;
      {
        if(kind===2&&owner.stableTextQuads){
          if(view&&owner.atlasScale){const q=this.glyphVertices.subarray(sourceVertex*16,sourceVertex*16+64),em=this.textStyles[sourceDraw]||Math.abs((q[33]-q[1])/(q[35]-q[3])),sx=Math.round(em*owner.scaleX*256)/256,sy=Math.round(em*owner.scaleY*256)/256;
            gl.uniform2f(owner.cacheSnapViewport,owner.width,owner.height);gl.uniformMatrix2fv(owner.cacheSnapUv,false,new Float32Array([sx/em/owner.scaleX*owner.atlasScale/ATLAS_SIZE,0,0,sy/em/owner.scaleY*owner.atlasScale/ATLAS_SIZE]));
          }else gl.uniform2f(owner.cacheSnapViewport,0,0);
        }
        const transform=owner.transform.slice();
        if(view){transform[6]+=owner.transform[0]*view[2]+owner.transform[3]*view[3];transform[7]+=owner.transform[1]*view[2]+owner.transform[4]*view[3];const edge=(v,max)=>Math.ceil(Math.max(0,Math.min(max,v))-.5),x0=edge(view[4]*owner.scaleX,owner.width),x1=edge(view[6]*owner.scaleX,owner.width),y0=edge(owner.height-view[7]*owner.scaleY,owner.height),y1=edge(owner.height-view[5]*owner.scaleY,owner.height);if(x1<=x0||y1<=y0)continue;gl.enable(gl.SCISSOR_TEST);gl.scissor(x0,y0,x1-x0,y1-y0);}
        drawTransform=transform;gl.uniformMatrix3fv(kind===0?owner.geometryTransform:kind===1?owner.textUniforms.transform:owner.cacheTransform,false,transform);
      }
      if(kind!==1)gl.drawArrays(gl.TRIANGLES,first,count);else owner.drawTextRange(this,first,count,drawTransform,this.paints.length?this.paints.subarray(sourceDraw*4,sourceDraw*4+4):null);
      if(view)gl.disable(gl.SCISSOR_TEST);
    }
  }
  dispose(){if(!this.invalid){this.owner.gl.deleteBuffer(this.geometry);this.owner.gl.deleteBuffer(this.text);this.owner.gl.deleteBuffer(this.cached);}this.owner.layers.delete(this);this.invalid=true;this.draws=new Uint32Array();this.glyphVertices=new Float32Array();this.textViews=new Float32Array();this.textStyles=new Float32Array();this.paints=new Float32Array();this.preparedDraws=null;this.preparedGroups=[];}
}

// Static resources are separate from glyph preparation and persist across poses.
class ModelLayer {
  constructor(owner){this.owner=owner;this.textures=new Map();this.batches=[];this.invalid=false;this.glyphVertices=new Float32Array();}
  setFrame(packet){
    const owner=this.owner;owner.assertReady();if(this.invalid)throw Error('Model layer is unavailable');
    if(!packet){this.batches=[];return;}
    const {vertices,batches,depth,textures=[]}=packet,gl=owner.gl;
    floats(vertices,36,'model triangles');
    if(vertices.length>12000*3*12||!Array.isArray(batches)||batches.length>16||!Array.isArray(depth)||depth.length!==2||depth.some(n=>!Number.isFinite(n)||Math.abs(n)>100000))throw Error('Invalid model frame dimensions');
    for(let i=0;i<vertices.length;i+=12){
      const v=vertices.subarray(i,i+12);
      if(v.some(n=>Math.abs(n)>100000)||v[2]<=0||v.subarray(3,5).some(n=>Math.abs(n)>64)||v.subarray(5,8).some(n=>Math.abs(n)>1.001)||v.subarray(8).some(n=>n<0||n>1))throw Error('Invalid model vertex');
    }
    const wanted=new Set(batches.map(b=>b.texture));if(wanted.size>4||textures.length>4)throw Error('Model texture budget');
    for(const b of batches)if(!Number.isInteger(b.first)||!Number.isInteger(b.count)||b.first<0||b.count<0||b.first%3||b.count%3||b.first>vertices.length/12||b.count>vertices.length/12-b.first||typeof b.doubleSided!=='boolean'||!/^[a-f0-9]{64}$/.test(b.texture))throw Error('Invalid model draw range');
    for(const [id,image]of this.textures)if(!wanted.has(id)){gl.deleteTexture(image);this.textures.delete(id);}
    for(const t of textures){
      if(!wanted.has(t.id)||!Number.isInteger(t.width)||!Number.isInteger(t.height)||t.width<1||t.height<1||t.width>1024||t.height>1024||!(t.pixels instanceof Uint8Array)||t.pixels.length!==t.width*t.height*4||!Array.isArray(t.repeat)||t.repeat.length!==2||t.repeat.some(v=>typeof v!=='boolean')||t.repeat.some(Boolean)&&((t.width&(t.width-1))||(t.height&(t.height-1))))throw Error('Invalid model texture');
      if(this.textures.has(t.id))continue;
      for(const [id,image]of this.textures)if(this.textures.size>=4&&!wanted.has(id)){gl.deleteTexture(image);this.textures.delete(id);}
      if(this.textures.size>=4)throw Error('Model texture cache budget');
      const image=gl.createTexture();if(!image)throw Error('Unable to allocate a model texture');
      gl.activeTexture(gl.TEXTURE0);gl.bindTexture(gl.TEXTURE_2D,image);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,gl.LINEAR);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MAG_FILTER,gl.LINEAR);
      gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_S,t.repeat[0]?gl.REPEAT:gl.CLAMP_TO_EDGE);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_T,t.repeat[1]?gl.REPEAT:gl.CLAMP_TO_EDGE);
      gl.pixelStorei(gl.UNPACK_ALIGNMENT,1);gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL,false);gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL,false);
      gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA,t.width,t.height,0,gl.RGBA,gl.UNSIGNED_BYTE,t.pixels);gl.pixelStorei(gl.UNPACK_ALIGNMENT,4);
      if(gl.getError()!==gl.NO_ERROR){gl.deleteTexture(image);throw Error('GPU rejected model texture');}this.textures.set(t.id,image);
    }
    for(const id of wanted)if(!this.textures.has(id))throw Error('Model frame references a missing texture');
    if(!this.program){
      this.program=program(gl,modelVertex,modelFragment);this.attributes=['position','texcoord','normal','color'].map(n=>attribute(gl,this.program,n));
      this.uniforms=Object.fromEntries(['transform','depth','image','linearTarget'].map(n=>[n,required(gl,this.program,n)]));
      this.buffer=gl.createBuffer();if(!this.buffer)throw Error('Unable to allocate a model buffer');
    }
    gl.bindBuffer(gl.ARRAY_BUFFER,this.buffer);gl.bufferData(gl.ARRAY_BUFFER,vertices,gl.STREAM_DRAW);
    if(gl.getError()!==gl.NO_ERROR)throw Error('GPU rejected model geometry');
    this.batches=batches;this.depth=depth;
  }
  resizeDepth(width,height){
    if(!this.depthBuffer)return;const gl=this.owner.gl;
    gl.bindRenderbuffer(gl.RENDERBUFFER,this.depthBuffer);gl.renderbufferStorage(gl.RENDERBUFFER,gl.DEPTH_COMPONENT16,width,height);
    if(gl.getError()!==gl.NO_ERROR)throw Error('Unable to resize model depth buffer');
  }
  draw(){
    if(!this.batches.length)return;const o=this.owner,gl=o.gl;o.assertReady();
    if(o.linearLight&&!this.depthBuffer){
      this.depthBuffer=gl.createRenderbuffer();if(!this.depthBuffer)throw Error('Unable to allocate model depth buffer');
      this.resizeDepth(o.width,o.height);gl.framebufferRenderbuffer(gl.FRAMEBUFFER,gl.DEPTH_ATTACHMENT,gl.RENDERBUFFER,this.depthBuffer);
      if(gl.checkFramebufferStatus(gl.FRAMEBUFFER)!==gl.FRAMEBUFFER_COMPLETE)throw Error('Model depth framebuffer is unavailable');
    }
    gl.useProgram(this.program);gl.uniformMatrix3fv(this.uniforms.transform,false,o.transform);gl.uniform2fv(this.uniforms.depth,this.depth);gl.uniform1i(this.uniforms.image,0);gl.uniform1f(this.uniforms.linearTarget,o.linearLight?1:0);
    gl.disable(gl.SCISSOR_TEST);gl.enable(gl.DEPTH_TEST);gl.depthFunc(gl.LESS);gl.depthMask(true);gl.clearDepth(1);gl.clear(gl.DEPTH_BUFFER_BIT);
    gl.enable(gl.BLEND);gl.blendFuncSeparate(gl.ONE,gl.ONE_MINUS_SRC_ALPHA,gl.ONE,gl.ONE_MINUS_SRC_ALPHA);
    o.useAttributes(this.attributes);gl.bindBuffer(gl.ARRAY_BUFFER,this.buffer);
    for(const [i,size,offset]of [[0,3,0],[1,2,12],[2,3,20],[3,4,32]])gl.vertexAttribPointer(this.attributes[i],size,gl.FLOAT,false,48,offset);
    gl.frontFace(gl.CCW);gl.cullFace(gl.BACK);
    try{for(const batch of this.batches){if(batch.doubleSided)gl.disable(gl.CULL_FACE);else gl.enable(gl.CULL_FACE);gl.activeTexture(gl.TEXTURE0);gl.bindTexture(gl.TEXTURE_2D,this.textures.get(batch.texture));gl.drawArrays(gl.TRIANGLES,batch.first,batch.count);}}
    finally{gl.disable(gl.CULL_FACE);gl.disable(gl.DEPTH_TEST);}
    if(gl.getError()!==gl.NO_ERROR)throw Error('GPU rejected the textured model draw');
  }
  dispose(){if(!this.invalid){const gl=this.owner.gl;for(const t of this.textures.values())gl.deleteTexture(t);if(this.buffer)gl.deleteBuffer(this.buffer);if(this.program)gl.deleteProgram(this.program);if(this.depthBuffer)gl.deleteRenderbuffer(this.depthBuffer);}this.textures.clear();this.batches=[];this.invalid=true;}
}

class WorldLayer {
 constructor(owner){this.owner=owner;this.resources=new Map();this.namespace=null;this.frame=null;this.gridInitialized=false;const gl=owner.gl;this.program=program(gl,worldVertex,worldFragment);this.gridProgram=program(gl,gridVertex,gridFragment);this.quad=gl.createBuffer();this.segment=attribute(gl,this.program,'segment');this.corner=attribute(gl,this.program,'corner');this.position=attribute(gl,this.gridProgram,'line');this.origin=required(gl,this.program,'origin');}
 setFrame(frame,namespace){const gl=this.owner.gl;if(namespace!==this.namespace){for(const v of this.resources.values())gl.deleteBuffer(v.buffer);this.resources.clear();this.namespace=namespace;}
  this.frame=frame;if(!frame){for(const v of this.resources.values())gl.deleteBuffer(v.buffer);this.resources.clear();return;}
  if(frame.keep.length>256||frame.draws.length>256||!Number.isFinite(frame.scale)||frame.scale<=0||frame.scale>8192||frame.extent.length!==2||frame.extent.some(n=>!Number.isFinite(n)||n<1||n>8192)||frame.draws.some(d=>d.origin.length!==2||d.origin.some(n=>!Number.isFinite(n)||Math.abs(n)>2e9)))throw Error('World frame bounds');
  const keep=new Set(frame.keep);for(const [id,v]of this.resources)if(!keep.has(id)){gl.deleteBuffer(v.buffer);this.resources.delete(id);}
  for(const u of frame.upserts){floats(u.vertices,6,'world endpoints');if(u.vertices.length%36||u.vertices.length>63*36||!keep.has(u.version))throw Error('World resource bounds');const old=this.resources.get(u.version);if(old)gl.deleteBuffer(old.buffer);const buffer=gl.createBuffer();gl.bindBuffer(gl.ARRAY_BUFFER,buffer);gl.bufferData(gl.ARRAY_BUFFER,u.vertices,gl.STATIC_DRAW);this.resources.set(u.version,{buffer,count:u.vertices.length/6});}
 }
 draw(){const f=this.frame;if(!f)return;const owner=this.owner,gl=owner.gl;gl.enable(gl.BLEND);gl.disable(gl.DEPTH_TEST);gl.disable(gl.SCISSOR_TEST);for(let i=2;i<5;i++)gl.disableVertexAttribArray(i);gl.enableVertexAttribArray(0);gl.disableVertexAttribArray(1);
  const projection=owner.transform;
  gl.useProgram(this.gridProgram);gl.uniformMatrix3fv(gl.getUniformLocation(this.gridProgram,'projection'),false,projection);gl.uniform3fv(gl.getUniformLocation(this.gridProgram,'grid'),new Float32Array(f.grid));
  gl.uniform2fv(gl.getUniformLocation(this.gridProgram,'extent'),new Float32Array(f.extent));const axis=gl.getUniformLocation(this.gridProgram,'axis');
  gl.bindBuffer(gl.ARRAY_BUFFER,this.quad);if(!this.gridInitialized){const data=[];for(let i=0;i<206;i++)for(const [t,s]of [[0,-1],[1,-1],[0,1],[0,1],[1,-1],[1,1]])data.push(i,t,s);gl.bufferData(gl.ARRAY_BUFFER,new Float32Array(data),gl.STATIC_DRAW);this.gridInitialized=true;}gl.enableVertexAttribArray(this.position);gl.vertexAttribPointer(this.position,3,gl.FLOAT,false,12,0);
  for(let i=0;i<2;i++){gl.uniform1f(axis,i);gl.drawArrays(gl.TRIANGLES,0,6*Math.min(206,Math.ceil(f.extent[i]/f.grid[0])+1));}
  gl.useProgram(this.program);gl.uniformMatrix3fv(gl.getUniformLocation(this.program,'projection'),false,projection);gl.uniform1f(gl.getUniformLocation(this.program,'scale'),f.scale);gl.uniform4f(gl.getUniformLocation(this.program,'tint'),94/255,218/255,231/255,1);gl.enableVertexAttribArray(1);
  for(const d of f.draws){const r=this.resources.get(d.version);if(!r)throw Error('Missing world GPU chunk');gl.uniform2fv(this.origin,new Float32Array(d.origin));gl.uniform1f(gl.getUniformLocation(this.program,'strokeWidth'),d.width??3);gl.uniform1f(gl.getUniformLocation(this.program,'pressure'),d.variable?1:0);gl.uniform4fv(gl.getUniformLocation(this.program,'tint'),new Float32Array(d.tint||[94/255,218/255,231/255,1]));gl.bindBuffer(gl.ARRAY_BUFFER,r.buffer);gl.enableVertexAttribArray(this.segment);gl.enableVertexAttribArray(this.corner);gl.vertexAttribPointer(this.segment,4,gl.FLOAT,false,24,0);gl.vertexAttribPointer(this.corner,2,gl.FLOAT,false,24,16);gl.drawArrays(gl.TRIANGLES,0,r.count);}
  for(let i=0;i<5;i++)gl.disableVertexAttribArray(i);owner.activeAttributes.clear();
 }
 dispose(){const gl=this.owner.gl;for(const v of this.resources.values())gl.deleteBuffer(v.buffer);this.resources.clear();gl.deleteBuffer(this.quad);gl.deleteProgram(this.program);gl.deleteProgram(this.gridProgram);this.frame=null;}
}
