import {director} from "./camera-director.js";
import {Pilot, sub, mul} from "./camera-pilot.js";


export function liveCamera(canvas, app, picture, feed) {
  if (canvas.ownerDocument) {
    // Fullscreen only the canvas. Its opaque backdrop covers the entire frame on refusal.
    const blackout = canvas.ownerDocument.createElement("style");
    blackout.textContent = `
      html { background: black !important; }
      body { visibility: hidden !important; background: black !important; }
      #picture:not(:fullscreen) { visibility: hidden !important; }
      #picture::backdrop { visibility: visible !important; background: black !important; }
    `;
    canvas.ownerDocument.head.append(blackout);
  }
  const ai=director(globalThis.chooseCameraShot,()=>true);
  const pilot=new Pilot(), seen=new Map();

  let frame=0, last=performance.now(), previous, anchor, lastView;
  const block=()=>{canvas.style.visibility="hidden";};
  const world={
    clear(p){
      if(!anchor) return p;
      const top=[p[0],Math.max(anchor[1]+18,p[1]+2),p[2]];
      const floor=picture.camera_ray(app,...top,0,-1,0,50);
      return [p[0],Math.max(p[1],top[1]-floor+1.5,anchor[1]+1),p[2]];
    },
    blocked(a,b){
      const delta=sub(b,a), span=Math.hypot(...delta);
      return span>1 && picture.camera_ray(app,...a,...mul(delta,1/span),span)<span-1;
    },
  };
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
        const v=old ? mul(sub(p,old.p),1/(time-old.at)) : [0,0,0];
        seen.set(person.id,{at:time,p,v});
      }
      const {v}=seen.get(person.id);
      actors.push({id:person.id,p,v,person:true,name:person.name.toLowerCase(),talking:person.speaking>now,
        driving:Math.hypot(v[0],v[2])>6,falling:v[1]<-4,flying:v[1]>4});
    }
    anchor??=Array.from(picture.eye(0,0,0)).slice(0,3);
    if(anchor.length!==3){anchor=null;block();return;}
    const points=[{id:"square",name:"tori",p:anchor},...actors,...state.places];
    const request=state.request && state.request.until>Date.now()/1000 ? state.request : undefined;
    if(previous?.until!==request?.until){
      previous=request;ai.invalidate();
      pilot.end=0;pilot.next=0;
    }
    // Queue the model asynchronously. A new shot never waits on the answer.
    const manual=request?.target && points.find(o=>o.name===request.target || o.id===request.target);
    const choice=ai.next(pilot.best||[],false,time>=pilot.end);
    const selected=manual || (!request && choice);
    if(selected && time>=pilot.end){
      pilot.best=[{...selected,shot:request?.action==="follow"?"follow":selected.shot}];
      pilot.next=time+1;
    }
    if(request?.action==="stay" && lastView){canvas.style.visibility="visible";return;}
    const view=pilot.frame(time,dt,points,world);
    if(!view){block();return;}
    const pos=view.position, d=sub(view.target,pos);
    const height=request?.action==="higher"?4:0;
    frame+=(height-frame)*(1-Math.exp(-dt*1.5));
    const fov=request?.action==="closer"?32:view.fov;
    const zoom=(lastView?.zoom||fov)+(fov-(lastView?.zoom||fov))*(1-Math.exp(-dt*1.5));
    picture.camera_pose(pos[0],pos[1]+frame,pos[2],Math.atan2(-d[0],-d[2]),Math.asin(d[1])-frame*.07,zoom);
    lastView={zoom};
    canvas.style.visibility="visible";
    canvas.style.opacity=String(view.opacity);
  };
}
