import {director} from "./camera-director.js";
import {Pilot, sub, mul} from "./camera-pilot.js";


export function liveCamera(canvas, app, picture, feed) {
  if (canvas.ownerDocument) {
    // The film contains only the game picture and the approved bubbles.
    const blackout = canvas.ownerDocument.createElement("style");
    blackout.textContent = `
      html { background: black !important; }
      body { visibility: hidden !important; background: black !important; }
      #picture:not(:fullscreen, #film:fullscreen > #picture), #film:not(:fullscreen) { display: none !important; }
      #film:fullscreen { background: black; }
      #picture::backdrop, #film::backdrop { visibility: visible !important; background: black !important; }
    `;
    canvas.ownerDocument.head.append(blackout);
  }
  const ai=director(globalThis.chooseCameraShot,()=>true);
  const pilot=new Pilot(), seen=new Map();

  let frame=0, last=performance.now(), previous, anchor, lastView;
  const film=canvas.closest?.("#film");
  function visibility(value) {
    canvas.style.visibility=value;
    if(film) film.style.visibility=value;
  }
  const block=()=>visibility("hidden");
  const world={
    clear(p){
      if(!anchor) return p;
      const top=[p[0],Math.max(anchor[1]+18,p[1]+2),p[2]];
      const floor=picture.camera_ray(app,...top,0,-1,0,50);
      return [p[0],Math.max(p[1],top[1]-floor+1.5,anchor[1]+1),p[2]];
    },
    blocked(a,b,near=1){
      const delta=sub(b,a), span=Math.hypot(...delta);
      return span>near && picture.camera_ray(app,...a,...mul(delta,1/span),span)<span-near;
    },
  };
  // A place of the settings can have `above` instead of a height: so many metres over the ground there, which is the
  // lowest of some points, as something may stand in the middle. `from` and `until` are in seconds since 1970.
  const heights=new Map();
  const ground=(o,time)=>{
    const old=heights.get(o.id);
    if(old && time-old.at<10) return old.y;
    const top=anchor[1]+40, all=[[0,0],[4,0],[-4,0],[0,4],[0,-4]].map(([x,z])=>picture.camera_ray(app,o.p[0]+x,top,o.p[2]+z,0,-1,0,90)).filter(far=>far<89);
    const y=all.length ? top-Math.max(...all) : old?.y ?? anchor[1]-2;
    heights.set(o.id,{at:time,y});
    return y;
  };
  const places=(all,time)=>all.filter(o=>!(Date.now()/1000<o.from) && !(Date.now()/1000>=o.until))
    .map(o=>o.above===undefined ? o : {...o,p:[o.p[0],ground(o,time)+o.above,o.p[2]]});
  return function tick(now,between){
    const time=now/1000, dt=Math.min(.1,(now-last)/1000);
    last=now;
    const state=feed();
    if(!state || state.hidden !== false || now >= state.expires){ai.invalidate(); block();return;}
    const actors=[];
    for(const person of state.people){
      if(!person.player)continue;
      const p=Array.from(picture.camera_person(app,person.player,between));
      if(!p.length)continue;
      p[1]-=.75;
      const old=seen.get(person.id);
      if(!old || time-old.at>.25){
        const now=old ? mul(sub(p,old.p),1/(time-old.at)) : [0,0,0];
        // Somebody who was taken elsewhere didn't run there.
        const v=!old || Math.hypot(...now)>60 ? [0,0,0] : old.v.map((o,i)=>o*.5+now[i]*.5);
        seen.set(person.id,{at:time,p,v});
      }
      const {v}=seen.get(person.id);
      actors.push({id:person.id,p,v,person:true,name:person.name.toLowerCase(),talking:person.speaking>now,
        moving:Math.hypot(v[0],v[2])>1.2,driving:Math.hypot(v[0],v[2])>8,falling:v[1]<-4,flying:v[1]>4});
    }
    anchor??=Array.from(picture.eye(0,0,0)).slice(0,3);
    if(anchor.length!==3){anchor=null;block();return;}
    const own=places(state.places,time);
    // Whoever stands at the edge of a place is seen from its open middle, and not through what is around it.
    for(const o of actors)if(!o.moving && !o.driving)for(const {radius,p} of own){
      const x=p[0]-o.p[0], z=p[2]-o.p[2], far=Math.hypot(x,z);
      if(far>2 && far<radius*2.5){o.angle=Math.atan2(x,z);break;}
    }
    const points=[...own.some(o=>o.id==="square") ? [] : [{id:"square",name:"tori",p:anchor}],...actors,...own];
    const request=state.request && state.request.until>Date.now()/1000 ? state.request : undefined;
    if(previous?.until!==request?.until){
      previous=request;ai.invalidate();
      pilot.end=0;pilot.next=0;
    }
    // Queue the model asynchronously. A new shot never waits on the answer.
    const manual=request?.target && points.find(o=>o.name===request.target || o.id===request.target);
    const choice=ai.next(pilot.best||[],false,time>=pilot.end);
    const selected=manual || (!request && choice && !pilot.lost(choice.id,time) && choice);
    if(selected && time>=pilot.end){
      pilot.best=[{...selected,shot:request?.action==="follow"?"follow":selected.shot}];
      pilot.next=time+1;
    }
    if(request?.action==="stay" && lastView){visibility("visible");return;}
    const view=pilot.frame(time,dt,points,world);
    if(!view){block();return;}
    const pos=view.position, d=sub(view.target,pos);
    const height=request?.action==="higher"?4:0;
    frame+=(height-frame)*(1-Math.exp(-dt*1.5));
    const fov=request?.action==="closer"?32:view.fov;
    const zoom=(lastView?.zoom||fov)+(fov-(lastView?.zoom||fov))*(1-Math.exp(-dt*1.5));
    picture.camera_pose(pos[0],pos[1]+frame,pos[2],Math.atan2(-d[0],-d[2]),Math.asin(d[1])-frame*.07,zoom);
    lastView={zoom};
    visibility("visible");
    canvas.style.opacity=String(view.opacity);
  };
}
