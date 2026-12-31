// Metres, seconds, Y up. The pilot has no access to chat or game inputs.
export const add = (a,b) => a.map((v,i) => v+b[i]);
export const sub = (a,b) => a.map((v,i) => v-b[i]);
export const mul = (a,k) => a.map(v => v*k);
const len = a => Math.hypot(...a);
const unit = a => mul(a,1/(len(a)||1));
const cap = (a,n) => len(a)>n ? mul(unit(a),n) : a;
const clamp = (x,l,h) => Math.min(h,Math.max(l,x));

export function sense(items, seen, time) {
  const weights = {talking:6, building:10, driving:10, moving:7, flying:9, falling:11, fireworks:16, animal:5, sunset:6};
  return items.filter(o => !o.exclude).map(o => {
    const group = o.person ? items.filter(p => p.person && !p.exclude && len(sub(o.p,p.p))<6) : [];
    const center = group.length>1 ? mul(group.reduce((sum,p)=>add(sum,p.p),[0,0,0]),1/group.length) : o.p;
    const radius = Math.max(o.radius||0,...group.map(p=>len(sub(center,p.p))));
    const action = Object.entries(weights).reduce((sum,[k,v])=>sum+(o[k]?v:0),0);
    const fresh = Math.min(5,(time-(seen.get(o.id)??-60))/10);
    return {...o, center, radius, score:action+Math.min(7,Math.max(0,group.length-1)*2)+fresh};
  }).sort((a,b)=>b.score-a.score).slice(0,5);
}

// What to do with what is seen. The moves take turns, so that the same one doesn't come twice in a row.
const moves = {
  fireworks: ["sky"],
  travel: ["follow","beside","lead"],
  building: ["in","circle","rise"],
  group: ["group","orbit","circle","rise","group","sink"],
  person: ["circle","sink","in","rise"],
  place: ["orbit","rise","wide","sink"],
};
const long = {orbit:22, rise:15, sink:15, follow:16, beside:12, lead:12, group:12, sky:20, front:10};
const plan = o => o.shots ?? moves[o.fireworks ? "fireworks" : o.driving||o.flying||o.moving ? "travel" : o.building ? "building" :
  o.radius>0.5 && o.person ? "group" : o.person ? "person" : "place"];
const turn = (a,b,k) => a+k*Math.atan2(Math.sin(b-a),Math.cos(b-a));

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
  lift=0;
  count=0;
  way=0;
  tries=0;
  high=false;
  // Those who couldn't be seen, such as deep in a forest, and until when they are left alone.
  hidden=new Map();
  lost(id,time) { return this.hidden.get(id)>time; }
  choose(o) {
    const all=plan(o);
    let shot=all[this.count++%all.length];
    if (shot===this.shot && all.length>1) shot=all[this.count++%all.length];
    return shot;
  }
  frame(time,dt,items,world) {
    if (time>=this.next) {
      this.best=sense(items.filter(o=>!this.lost(o.id,time)),this.seen,time);
      this.next=Math.floor(time)+1;
    }
    if (time>=this.end && this.best.length) {
      const o=this.best[0];
      this.id=o.id;
      this.start=time;
      this.seen.set(o.id,time);
      this.shot=o.shot || this.choose(o);
      this.end=time+clamp(o.duration||long[this.shot]||10,6,25);
      this.side=0;
      this.lift=0;
      this.blocked=0;
      this.tries=0;
      this.high=false;
      this.hand=this.count%2 ? 1 : -1;
      this.way=undefined;
      this.fresh=true;
    }
    const o=items.find(p=>p.id===this.id) ?? this.best[0];
    if (!o) return this.last;
    // A shot begins when the picture comes back, if it began in the dark.
    const s=Math.max(0,time-this.start), t=clamp(s/(this.end-this.start),0,1), soft=t*t*(3-2*t);
    const v=o.v||[0,0,0];
    const group=sense([o,...items.filter(p=>p!==o && p.person)],this.seen,time).find(p=>p.id===o.id);
    const target=add(group?.center||o.p,cap(mul(v,0.75),3));
    const radius=Math.max(o.radius||0,group?.radius||0);
    // Behind whoever goes somewhere. It turns slowly, and stays as it is when they stop.
    if (Math.hypot(v[0],v[2])>0.7) {
      const back=Math.atan2(-v[0],-v[2]);
      this.way=this.way===undefined ? back : turn(this.way,back,1-Math.exp(-dt*1.2));
    }
    const way=this.way??0;
    let aim=target;
    let angle=o.angle??0, distance=9, height=4, fov=47;
    switch(this.shot) {
      case "in": distance=14-8*t; height=6-4*t; fov=43; break;
      case "circle": angle+=this.hand*1.55*(t-0.5); distance=8; height=2.8; break;
      case "follow": angle+=way; distance=7.5-1.5*t; height=2.6; break;
      case "beside": angle+=way+this.hand*Math.PI/2; distance=8; height=1.6; break;
      case "lead": angle+=way+Math.PI+this.hand*0.35; distance=8; height=1.4; break;
      case "orbit": angle+=this.hand*2.4*t; distance=12; height=4.5+1.5*Math.sin(t*Math.PI); fov=50; break;
      case "rise": angle+=this.hand*0.35*t; distance=10; height=1+11*soft; fov=50; break;
      case "sink": angle+=this.hand*0.35*t; distance=10; height=12-11*soft; fov=50; break;
      // All of them, from the height of their eyes.
      case "group": angle+=this.hand*(0.5*t-0.25); distance=radius*2.2+6.5-1.5*soft; height=0.5; fov=42; break;
      // Straight at something that has a front, such as the clock.
      case "front": distance=15-4*soft; height=-1.5; fov=42; break;
      // Low over the square, with the numbers and the rockets behind it.
      case "sky": angle+=0.3*(this.count%3-1)+0.08*Math.sin(s*0.3); distance=9; height=4+1.5*(this.count%2)+1.5*t; fov=64;
        aim=add(target,[-40*Math.sin(angle),13,-40*Math.cos(angle)]); break;
      case "over": distance=Math.hypot(7-14*t,5); angle+=Math.atan2(7-14*t,5); height=10; fov=55; break;
      case "wide": height=6; distance=17; fov=51; break;
      default: height=4+0.22*Math.sin(s*0.55); distance=12; angle+=0.08*Math.sin(s*0.4);
    }
    if (this.pos && s>0 && this.shot!=="sky" && (this.high || world.blocked(this.pos.p,target,1+(o.person ? 0 : radius)))) this.blocked+=dt;
    else this.blocked=0;
    if (this.blocked>1) {
      // A move of its own goes on over what is in the way. Others look from another side.
      if (["orbit","rise","sink","group","front","follow","lead","beside"].includes(this.shot) && this.lift<6 && !this.high) this.lift+=3;
      else this.side+=Math.PI/2;
      this.blocked=0;
      // Something is always in the way: it looks at something else for a while.
      if (++this.tries>=3 && o.person) {
        this.hidden.set(o.id,time+40);
        this.end=time;
        this.next=0;
      }
    }
    height+=this.lift;
    if (!["over","group","front","sky"].includes(this.shot)) distance=Math.max(distance,radius*2.9);
    const from=side=>add(target,[distance*Math.sin(angle+side),height,distance*Math.cos(angle+side)]);
    // It begins on a side from which one sees, and not on top of something high, such as a dragon.
    if (this.fresh && !["front","sky"].includes(this.shot)) {
      const bad=side=>{ const p=world.clear(from(side)); return p[1]-from(side)[1]+(world.blocked(p,target,1+(o.person ? 0 : radius)) ? 6 : 0); };
      const sides=[0,1,-1,2,-2,3].map(n=>({side:n*Math.PI/3,bad:bad(n*Math.PI/3)}));
      this.side=sides.find(s=>s.bad<2)?.side ?? sides.reduce((a,b)=>b.bad<a.bad ? b : a).side;
    }
    const goal=from(this.side);
    this.high=world.clear(goal)[1]-goal[1]>4;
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
      this.aim=new Spring(aim);
      this.zoom=new Spring([fov]);
    }
    // From far away it cuts through black, and doesn't rush there.
    if (this.fresh) {
      if (len(sub(this.pos.p,desired))>9 || world.hill?.(this.pos.p,target)) { this.fade=time; this.start+=0.5; }
      this.fresh=false;
    }
    const phase=time-(this.fade??-10);
    if (phase>=0.5 && phase<1 && !this.cut) {
      this.pos.reset(desired); this.aim.reset(aim); this.zoom.reset([fov]); this.cut=true;
    }
    if (phase>=1) this.cut=false;
    const n=Math.max(1,Math.ceil(dt*120)), pace=len(v)+4;
    // It stands still while the picture goes dark.
    if (phase>=0.5) for (let i=0;i<n;i++) {
      this.pos.step(desired,dt/n,2,Math.max(7,pace),Math.max(5,pace*0.8));
      this.aim.step(aim,dt/n,2,Math.max(6,pace),Math.max(5,pace*0.8));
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
