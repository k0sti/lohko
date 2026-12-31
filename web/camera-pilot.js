// Metres, seconds, Y up. The pilot has no access to chat or game inputs.
export const add = (a,b) => a.map((v,i) => v+b[i]);
export const sub = (a,b) => a.map((v,i) => v-b[i]);
export const mul = (a,k) => a.map(v => v*k);
const len = a => Math.hypot(...a);
const unit = a => mul(a,1/(len(a)||1));
const cap = (a,n) => len(a)>n ? mul(unit(a),n) : a;
const clamp = (x,l,h) => Math.min(h,Math.max(l,x));

export function sense(items, seen, time) {
  const weights = {talking:6, building:10, driving:10, flying:9, falling:11, fireworks:16, animal:5, sunset:6};
  return items.filter(o => !o.exclude).map(o => {
    const group = o.person ? items.filter(p => p.person && !p.exclude && len(sub(o.p,p.p))<6) : [];
    const center = group.length>1 ? mul(group.reduce((sum,p)=>add(sum,p.p),[0,0,0]),1/group.length) : o.p;
    const radius = Math.max(o.radius||0,...group.map(p=>len(sub(center,p.p))));
    const action = Object.entries(weights).reduce((sum,[k,v])=>sum+(o[k]?v:0),0);
    const fresh = Math.min(5,(time-(seen.get(o.id)??-60))/10);
    return {...o, center, radius, score:action+Math.min(7,Math.max(0,group.length-1)*2)+fresh};
  }).sort((a,b)=>b.score-a.score).slice(0,5);
}

// Critical damping with separate velocity and acceleration bounds.
class Spring {
  constructor(p) { this.reset(p); }
  reset(p) { this.p=p; this.v=mul(p,0); }
  step(target,dt,w,speed,accel) {
    const a=cap(sub(mul(sub(target,this.p),w*w),mul(this.v,2*w)),accel);
    this.v=cap(add(this.v,mul(a,dt)),speed);
    this.p=add(this.p,mul(this.v,dt));
  }
}

export class Pilot {
  seen=new Map();
  next=0;
  end=0;
  side=0;
  blocked=0;
  frame(time,dt,items,world) {
    if (time>=this.next) {
      this.best=sense(items,this.seen,time);
      this.next=Math.floor(time)+1;
    }
    if (time>=this.end && this.best.length) {
      const o=this.best[0];
      this.id=o.id;
      this.start=time;
      this.end=time+clamp(o.duration||10,6,25);
      this.seen.set(o.id,time);
      this.shot=o.shot || (o.driving||o.flying ? "follow" : o.fireworks ? "wide" :
        o.talking ? "circle" : o.building ? "in" : o.animal ? "over" : "still");
      this.side=0;
      this.blocked=0;
    }
    const o=items.find(p=>p.id===this.id) ?? this.best[0];
    if (!o) return this.last;
    const s=time-this.start, t=s/(this.end-this.start);
    const v=o.v||[0,0,0];
    const group=sense([o,...items.filter(p=>p!==o && p.person)],this.seen,time).find(p=>p.id===o.id);
    const target=add(group?.center||o.p,cap(mul(v,0.75),3));
    const radius=Math.max(o.radius||0,group?.radius||0);
    let angle=o.angle??0, distance=9, height=4, fov=47;
    switch(this.shot) {
      case "in": distance=14-8*t; height=6-4*t; fov=43; break;
      case "circle": angle+=1.55*t; distance=8; height=2.8; break;
      case "follow": angle+=Math.atan2(-v[0],-v[2]); distance=8; height=3; break;
      case "beside": angle+=Math.atan2(-v[2],v[0]); distance=9; height=3; break;
      case "over": distance=Math.hypot(7-14*t,5); angle+=Math.atan2(7-14*t,5); height=10; fov=55; break;
      case "wide": height=6; distance=17; fov=51; break;
      default: height=4+0.22*Math.sin(s*0.55); distance=12; angle+=0.08*Math.sin(s*0.4);
    }
    if (this.pos && world.blocked(this.pos.p,target)) this.blocked+=dt;
    else this.blocked=0;
    if (this.blocked>1) { this.side+=Math.PI/2; this.blocked=0; }
    angle+=this.side;
    if (this.shot!=="over") distance=Math.max(distance,radius*2.9);
    const goal=add(target,[distance*Math.sin(angle),height,distance*Math.cos(angle)]);
    const safe=p=>{
      p=world.clear(p);
      for (const person of items.filter(x=>x.person)) {
        const d=sub(p,person.p);
        if (len(d)<3) p=add(person.p,mul(len(d)?unit(d):[0,1,0],3));
      }
      return world.clear(p);
    };
    const desired=safe(goal);
    if (!this.pos) {
      this.pos=new Spring(desired);
      this.aim=new Spring(target);
      this.zoom=new Spring([fov]);
    }
    if (s===0 && (len(sub(this.pos.p,desired))>80 || world.hill?.(this.pos.p,target))) this.fade=time;
    const phase=time-(this.fade??-10);
    if (phase>=0.5 && phase<1 && !this.cut) {
      this.pos.reset(desired); this.aim.reset(target); this.zoom.reset([fov]); this.cut=true;
    }
    if (phase>=1) this.cut=false;
    const n=Math.max(1,Math.ceil(dt*120));
    for (let i=0;i<n;i++) {
      this.pos.step(desired,dt/n,2,7,5);

      this.aim.step(target,dt/n,2,6,5);
      this.zoom.step([fov],dt/n,2,8,7);
    }
    this.pos.p=safe(this.pos.p);
    const delta=unit(sub(this.aim.p,this.pos.p));
    const yaw=Math.atan2(delta[0],delta[2]), pitch=Math.asin(clamp(delta[1],-0.98,0.98));
    this.rotation??=new Spring([yaw,pitch]);
    const diff=yaw-this.rotation.p[0];
    const heading=this.rotation.p[0]+Math.atan2(Math.sin(diff),Math.cos(diff));
    for (let i=0;i<n;i++) this.rotation.step([heading,pitch],dt/n,5,0.95,1.4);
    if (phase>=0.5 && phase<0.5+dt) this.rotation.reset([yaw,pitch]);
    const [a,b]=this.rotation.p;
    const direction=[Math.sin(a)*Math.cos(b),Math.sin(b),Math.cos(a)*Math.cos(b)];
    return this.last={position:this.pos.p, target:add(this.pos.p,direction), fov:this.zoom.p[0],
      opacity:Math.min(1,Math.abs(phase*2-1)), shot:this.shot};
  }
}
