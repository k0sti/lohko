import {test,expect} from "bun:test";
import {Pilot,sense,sub} from "../camera-pilot.js";

const clear={clear:p=>p,blocked:()=>false};
const p=[0,1,0];
test("top five use activity, groups and novelty",()=>{
 const items=Array.from({length:10},(_,i)=>({id:i,p:[i,0,0]}));
 items[6].fireworks=true;
 items[9].building=true;
 items[1].person=items[2].person=true;
 const top=sense(items,new Map([[0,1]]),2);
 expect(top.map(x=>x.id)).toEqual([6,9,1,2,3]);
 expect(top[2].center).toEqual([1.5,0,0]);
});
test("all shots keep a level, finite view outside personal space",()=>{
 for(const shot of ["circle","over","in","follow","beside","still","wide","orbit","rise","sink","group","lead","sky"]){
  const pilot=new Pilot();
  for(let i=0;i<240;i++){
   const view=pilot.frame(i/24,1/24,[{id:1,person:true,p,shot,v:[1,0,0]}],clear);
   expect(Math.hypot(...sub(view.position,p))).toBeGreaterThanOrEqual(3);
   expect(Math.hypot(...sub(view.target,view.position))).toBeCloseTo(1);
   expect(Math.hypot(...pilot.pos.v)).toBeLessThanOrEqual(7.000001);
  }
 }
});
test("occlusion switches sides, long moves fade, short shots clamp",()=>{
 const pilot=new Pilot();
 const items=[{id:1,p,duration:1,shot:"still"}];
 for(let i=0;i<36;i++)pilot.frame(i/24,1/24,items,{...clear,blocked:()=>true});
 expect(pilot.side).toBeGreaterThan(0);
 expect(pilot.end).toBe(6);
 items[0].p=[100,1,0];
 for(let i=144;i<=168;i++){
  const view=pilot.frame(i/24,1/24,items,clear);
  if(i===156)expect(view.opacity).toBe(0);
 }
 expect(Math.abs(pilot.pos.p[0]-100)).toBeLessThan(1);
});
const film=(items,seconds,move=()=>{})=>{
 const pilot=new Pilot(), all=[];
 for(let i=0;i<seconds*24;i++){ move(i/24); all.push({...pilot.frame(i/24,1/24,items,clear),at:i/24}); }
 return {pilot,all};
};
test("it rises and sinks slowly, and goes around a place",()=>{
 const height=shot=>film([{id:1,p,shot}],14).all.map(v=>v.position[1]);
 const up=height("rise"), down=height("sink");
 expect(up.at(-1)-up[24]).toBeGreaterThan(8);
 expect(down[24]-down.at(-1)).toBeGreaterThan(8);
 const around=film([{id:1,p,shot:"orbit"}],20).all.map(v=>Math.atan2(v.position[0],v.position[2]));
 expect(Math.abs(around.at(-1)-around[0])).toBeGreaterThan(1.5);
});
test("it stays with someone who runs, also around a corner and when they stop",()=>{
 const who={id:1,person:true,moving:true,p:[0,1,0],v:[0,0,6],shot:"follow"};
 let was=0;
 const {all}=film([who],15,time=>{
  who.v=time<6 ? [0,0,6] : time<11 ? [6,0,0] : [0,0,0];
  who.p=who.p.map((x,i)=>x+who.v[i]*(time-was)); was=time;
  who.path=[...who.path||[],who.p];
 });
 all.forEach((v,i)=>{ if(i>48) expect(Math.hypot(...sub(v.position,who.path[i]))).toBeLessThan(16); });
 // Behind them at the end.
 expect(all.at(-1).position[0]).toBeLessThan(who.p[0]-3);
});
test("a group is all in the picture, and the moves take turns",()=>{
 const people=[-3,-1,1,3].map((x,id)=>({id,person:true,p:[x,1,0]}));
 const {all}=film(people.map(o=>({...o,shot:"group"})),10), v=all.at(-1);
 const ahead=sub(v.target,v.position);
 for(const {p} of people){
  const to=sub(p,v.position), far=Math.hypot(...to);
  const off=Math.acos((ahead[0]*to[0]+ahead[1]*to[1]+ahead[2]*to[2])/far)*180/Math.PI;
  expect(off).toBeLessThan(v.fov/2*16/9);
 }
 const shots=film(people,100).all.map(v=>v.shot).filter((s,i,l)=>s!==l[i-1]);
 expect(new Set(shots).size).toBeGreaterThan(3);
});
test("the fireworks are above the middle of the picture's lower edge",()=>{
 const {all}=film([{id:1,p,fireworks:true,angle:5.236}],8), v=all.at(-1), d=sub(v.target,v.position);
 expect(d[1]).toBeGreaterThan(0.1);
 expect(d[0]).toBeGreaterThan(0.5);
});
test("it leaves someone who can't be seen, and comes back later",()=>{
 const pilot=new Pilot(), hidden={clear:p=>p,blocked:(a,b)=>b[0]>50};
 const items=[{id:"woods",person:true,talking:true,p:[100,1,0]},{id:"square",p}];
 const ids=[];
 for(let i=0;i<100*24;i++){ pilot.frame(i/24,1/24,items,hidden); ids.push(pilot.id); }
 expect(ids[0]).toBe("woods");
 expect(ids[8*24]).toBe("square");
 expect(ids.slice(8*24,38*24)).not.toContain("woods");
 expect(ids.slice(38*24)).toContain("woods");
});
test("it begins on a free side, and not on top of what is high there",()=>{
 // Something 20 m high at z over 3, where shots without an angle begin.
 const dragon={clear:p=>p[2]>3 ? [p[0],Math.max(p[1],20),p[2]] : p,blocked:a=>a[2]>3};
 for(const shot of ["circle","in","group"]){
  const pilot=new Pilot();
  for(let i=0;i<24*4;i++) expect(pilot.frame(i/24,1/24,[{id:1,person:true,p,shot}],dragon).position[1]).toBeLessThan(12);
 }
});
