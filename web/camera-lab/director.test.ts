import {test, expect} from "bun:test";
import {director} from "../camera-director.js";
import {model} from "../camera-model";
import {mkdtempSync,rmSync} from "node:fs";

const items=[{id:1,name:"Not shared",p:[1,2,3],talking:true},{id:2,driving:true}];
const answer={index:1,shot:"beside",duration:11};
test("local ranking never waits for the model, no names or positions leave the camera",async()=>{
 let time=0;
 const reply=Promise.withResolvers<any>();
 const decide=director((data:any)=>{
   expect(JSON.stringify(data)).not.toContain("Not shared");
   expect(data.options[0]).toEqual({activity:["talking"],group:false});
   return reply.promise;
 },()=>true,()=>time);
 expect(decide.next(items)).toEqual(items[0]);
 await Bun.sleep(1);
 reply.resolve(answer);
 await Bun.sleep(1);
 time=100;
 expect(decide.next(items)).toMatchObject({id:2,shot:"beside",duration:11});
 expect(decide.next(items)).toEqual(items[0]);
});
test("stale, invalid, excluded or unaffordable suggestions are ignored",async()=>{
 for(const bad of [{...answer,index:9},{...answer,shot:"run"},{...answer,duration:30},null]){
   const d=director(async()=>bad,()=>true);
   d.next(items);
   await Bun.sleep(1);
   expect(d.next(items)).toEqual(items[0]);
 }
 const d=director(async()=>answer,()=>true);
 d.next(items);
 await Bun.sleep(1);
 expect(d.next([items[0],{...items[1],exclude:true}])).toEqual(items[0]);
 const busy=director(async()=>answer,()=>false);
 busy.next(items);
 await Bun.sleep(1);
 expect(busy.next(items)).toEqual(items[0]);
});
test("daily reservations persist across restarts and failures, send only allowed fields",async()=>{
 const folder=mkdtempSync("/tmp/camera-model-");
 try{
  const path=folder+"/budget.sqlite";
  const config={port:8081,name:"test",dailyCents:200,maximumCentsPerCall:100};
  let calls=0;
  const fake=async(url:string,init:any)=>{
    expect(url).toBe("http://127.0.0.1:8081/v1/chat/completions");
    expect(init.body).not.toContain("secret");
    if(++calls===1)throw Error();
    return Response.json({choices:[{message:{content:JSON.stringify(answer)}}]});
  };
  const ask=()=>model(config,path,fake as any)!({options:[{activity:["secret"]},{name:"secret"}]});
  await expect(ask()).rejects.toThrow();
  expect(await ask()).toEqual(answer);
  expect(await ask()).toBeUndefined();
  expect(calls).toBe(2);
 }finally{rmSync(folder,{recursive:true,force:true});}
});

test("the next cut consumes an answer once, opt-out invalidates pending work", async()=>{
 const d=director(async()=>answer,()=>true);
 d.next(items,false,false);
 await Bun.sleep(1);
 expect(d.next(items,false,false)).toBeUndefined();
 expect(d.next(items)).toMatchObject({id:2,shot:"beside"});
 d.next(items,true,false);
 d.invalidate();
 await Bun.sleep(1);
 expect(d.next(items)).toEqual(items[0]);
});
