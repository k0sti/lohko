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
 for(const shot of ["circle","over","in","follow","beside","still","wide"]){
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
 const items=[{id:1,p,duration:1}];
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
