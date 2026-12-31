// See makeCable(...) in source/Main.dc.html for how it is called.
function makeCable(o){
const N=24,LEN=42,pts=[],prev=[],pin=new Array(N+1).fill(false),tip={x:0,y:0,vx:0,vy:0};
let th=0,spring={r:.5,d:1},drag=null,magnet=null,mel=null,running=false,quiet=0,last=0,placed=false,glint=null,settled=null,raf=0,ledT=0;
const fr=()=>{const w=o.win.getBoundingClientRect();return{l:w.left,t:w.top,k:w.width/o.win.offsetWidth||1}};
const mid=(el,f)=>{const r=el.getBoundingClientRect();return{x:(r.left-f.l)/f.k,y:(r.top+r.height/2-f.t)/f.k,w:r.width/f.k}};
const src=()=>mid(o.boot,fr());
const plist=()=>{const f=fr();return o.ports().map(p=>{const m=mid(p.el,f);return{key:p.key,el:p.el,x:m.x+m.w/2,y:m.y}})};
const at=e=>{const f=fr();return{x:(e.clientX-f.l)/f.k,y:(e.clientY-f.t)/f.k}};
const sm=t=>{const c=Math.max(0,Math.min(1,t));return c*c*(3-2*c)},ang=(a,b)=>Math.atan2(Math.sin(b-a),Math.cos(b-a));
const near=(p,reach,ps)=>{let b=null;for(const q of ps){const d=Math.hypot(q.x-p.x,q.y-p.y);if(d<reach&&(!b||d<b.d))b={...q,d}}return b};
const mark=el=>{if(mel===el)return;if(mel)mel.firstElementChild.dataset.magnet='';mel=el;if(el)el.firstElementChild.dataset.magnet='1'};
const goal=()=>plist().find(p=>p.key===o.target())||{x:60,y:200,key:null};
function still(s,e){const b=Math.min(46,Math.max(8,(s.x-4)*.6));for(let i=0;i<=N;i++){const t=i/N,u=1-t,c1=s.x-b,c2=e.x-b;
const p={x:u*u*u*s.x+3*u*u*t*c1+3*u*t*t*c2+t*t*t*e.x,y:u*u*u*s.y+3*u*u*t*s.y+3*u*t*t*e.y+t*t*t*e.y};pts[i]=p;prev[i]={...p}}}
function sim(dt,s,e,docked){const D=Math.hypot(e.x-s.x,e.y-s.y),b=Math.min(30,Math.max(8,(s.x-8)*.55),D*.3+6),seg=(D+8*b*b/(3*Math.max(D,1))+12)/N,gx=-900*dt*dt,gy=380*dt*dt;
pin.fill(false);pin[0]=pin[1]=pin[N]=true;if(docked)pin[N-1]=true;let mo=0;
for(let i=0;i<=N;i++){if(pin[i])continue;const p=pts[i],q=prev[i];let vx=(p.x-q.x)*.94,vy=(p.y-q.y)*.94;const v=Math.hypot(vx,vy);if(v>40){vx*=40/v;vy*=40/v}mo=Math.max(mo,v);q.x=p.x;q.y=p.y;p.x+=vx+gx;p.y+=vy+gy}
const fix=(i,x,y)=>{pts[i].x=prev[i].x=x;pts[i].y=prev[i].y=y};
for(let k=0;k<24;k++){fix(0,s.x,s.y);fix(1,s.x-seg,s.y);fix(N,e.x,e.y);if(docked)fix(N-1,e.x-seg*Math.cos(th),e.y-seg*Math.sin(th));
for(let i=0;i<N;i++){const p=pts[i],q=pts[i+1],dx=q.x-p.x,dy=q.y-p.y,d=Math.hypot(dx,dy)||1e-4,f=(d-seg)/d,a=pin[i]?0:1,c=pin[i+1]?0:1,m=a+c;if(!m)continue;p.x+=dx*f*a/m;p.y+=dy*f*a/m;q.x-=dx*f*c/m;q.y-=dy*f*c/m}
for(let i=2;i<N-1;i++)if(pts[i].x<9)pts[i].x=9}return mo}
function draw(){let d='M'+pts[0].x.toFixed(1)+' '+pts[0].y.toFixed(1);for(let i=1;i<N;i++)d+='Q'+pts[i].x.toFixed(1)+' '+pts[i].y.toFixed(1)+' '+((pts[i].x+pts[i+1].x)/2).toFixed(1)+' '+((pts[i].y+pts[i+1].y)/2).toFixed(1);
d+='L'+pts[N].x.toFixed(1)+' '+pts[N].y.toFixed(1);for(const k in o.paths)o.paths[k]&&o.paths[k].setAttribute('d',d);
o.plug.style.transform='translate('+tip.x.toFixed(2)+'px,'+tip.y.toFixed(2)+'px) rotate('+th.toFixed(4)+'rad)'}
const end=()=>({x:tip.x-LEN*Math.cos(th),y:tip.y-LEN*Math.sin(th)});
function step(now){const dt=Math.min(1/30,Math.max(1/240,(now-last)/1000||1/60));last=now;const s=src(),ps=plist(),calm=o.reduced.matches;let docked=false,aim=null;
if(drag){const raw={x:drag.x+drag.ox,y:drag.y+drag.oy};magnet=near(raw,46,ps);mark(magnet&&magnet.el);const k=magnet?sm(1-magnet.d/46):0;tip.x=raw.x+(magnet?(magnet.x-raw.x)*k:0);tip.y=raw.y+(magnet?(magnet.y-raw.y)*k:0);aim=magnet?k:null}
else{const g=goal(),off=Math.hypot(tip.x-g.x,tip.y-g.y);docked=true;
if(calm||(g.key&&g.key===settled&&off<40)){tip.x=g.x;tip.y=g.y;tip.vx=tip.vy=0;settled=g.key}
else{settled=null;const w=2*Math.PI/spring.r,st=w*w,da=2*spring.d*w,h=dt/4;for(let i=0;i<4;i++){tip.vx+=(-st*(tip.x-g.x)-da*tip.vx)*h;tip.vy+=(-st*(tip.y-g.y)-da*tip.vy)*h;tip.x+=tip.vx*h;tip.y+=tip.vy*h}
if(Math.hypot(tip.x-g.x,tip.y-g.y)<.1&&Math.hypot(tip.vx,tip.vy)<2){tip.x=g.x;tip.y=g.y;tip.vx=tip.vy=0;settled=g.key;spring={r:.5,d:1}}}}
const free=Math.atan2(tip.y-pts[N-2].y,tip.x-pts[N-2].x);let want=docked?0:free;if(aim!=null)want=free+ang(free,0)*aim;const turn=ang(th,want);th+=calm||docked?turn:turn*.3;
let mo=0;if(calm)still(s,end());else mo=sim(dt,s,end(),docked&&!drag);
const G=o.paths.f;if(glint&&G){const p=(now-glint)/900;if(p>=1){glint=null;G.setAttribute('opacity','0')}else{G.style.strokeDashoffset=String(46-p*1046);G.setAttribute('opacity',String(Math.sin(Math.PI*p)))}}
o.plug.dataset.free=drag&&!(magnet&&magnet.d<14)?'1':'';draw();
quiet=!drag&&!glint&&mo<.02&&Math.abs(turn)<.0005&&Math.hypot(tip.vx,tip.vy)<.5?quiet+1:0}
function frame(now){step(now);if(quiet<40)raf=requestAnimationFrame(frame);else running=false}
function wake(){if(!placed){const g=goal();if(!g.key)return;tip.x=g.x;tip.y=g.y;th=0;still(src(),end());settled=g.key;placed=true;draw()}
quiet=0;if(!running){running=true;last=performance.now();raf=requestAnimationFrame(frame)}}
return{wake,stop(){cancelAnimationFrame(raf);clearTimeout(ledT)},
pulse(){if(o.reduced.matches||drag)return;glint=performance.now();if(o.led){o.led.setAttribute('fill','#FFFFFF');clearTimeout(ledT);ledT=setTimeout(()=>o.led.setAttribute('fill','#FF9A4D'),1100)}wake()},
down(e){if(e.button)return;e.currentTarget.setPointerCapture(e.pointerId);const p=at(e);drag={x:p.x,y:p.y,ox:tip.x-p.x,oy:tip.y-p.y,sx:p.x,sy:p.y,moved:false,h:[{...p,t:performance.now()}]};o.plug.dataset.lift='1';wake()},
move(e){if(!drag)return;const p=at(e),n=performance.now();drag.x=p.x;drag.y=p.y;if(Math.hypot(p.x-drag.sx,p.y-drag.sy)>3)drag.moved=true;drag.h.push({...p,t:n});while(drag.h.length>2&&n-drag.h[0].t>110)drag.h.shift()},
up(e){if(!drag)return;const d=drag;drag=null;o.plug.dataset.lift='';const got=magnet;magnet=null;mark(null);if(!d.moved){o.onTap();wake();return}
const a=d.h[0],b=d.h[d.h.length-1],t=Math.max(.008,(b.t-a.t)/1000),v={x:(b.x-a.x)/t,y:(b.y-a.y)/t};let c=e.type==='pointerup'?got:null;
if(!c&&e.type==='pointerup'&&Math.hypot(v.x,v.y)>250)c=near({x:tip.x+v.x*.099,y:tip.y+v.y*.099},70,plist());
tip.vx=v.x;tip.vy=v.y;spring={r:.42,d:.8};settled=null;if(c&&c.key!==o.target())o.onPlug(c.key);wake()}}}
