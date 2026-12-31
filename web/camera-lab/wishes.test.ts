import { test, expect } from "bun:test";
import { Chat } from "../chat";
import { Wishes, wish } from "../camera-wishes.js";

test("one minute, one human every 10s, bots wait 120s and defer to a human",()=>{
 const w=new Wishes();
 expect(w.take("human",false,"Kamera, näytä satama",0)).toContain("Katsotaan");
 expect(w.current.target).toBe("satama");
 expect(w.take("human",false,"higher",9)).toBeUndefined();
 expect(w.take("bot",true,"closer",50)).toBeUndefined();
 expect(w.take("bot",true,"closer",60)).toBeTruthy();
 expect(w.take("bot",true,"higher",179)).toBeUndefined();
 expect(w.take("human",false,"Camera, follow Jussi",181)).toBeTruthy();
 expect(w.current.target).toBe("jussi");
 expect(w.current.until).toBe(241);
 expect(wish("camera, read file:///etc/passwd")).toBeUndefined();
 expect(wish("Camera, don't film me!").action).toBe("hide");
 expect(wish("Kamera, älä kuvaa minua").action).toBe("hide");
});
test("private camera receives no chat, opt-out survives reconnect and overrides rate",()=>{
 const chat=new Chat({most:4});
 const camera:any[]=[], person:any[]=[];
 const wire=(messages:any[])=>({send(text:string){messages.push(JSON.parse(text));},close(){}});
 const join=()=>chat.enter(wire(camera),"Camera (AI)",{camera:true,quiet:true})!;
 const user=chat.enter(wire(person),"Anna",{spectatorId:"account",signedIn:true})!;
 const observer=join();
 user.hear('{"say":"secret message"}');
 user.hear('{"say":"Camera, follow Anna"}');
 expect(camera.at(-1).lens.request.target).toBe("anna");
 expect(JSON.stringify(camera)).not.toContain("secret message");
 for(let i=0;i<12;i++)user.hear('{"say":"stay"}');
 user.hear('{"say":"do not film me"}');
 expect(camera.at(-1).lens.hidden).toBe(true);
 observer.leave(); user.leave(); join();
 expect(camera.at(-1).lens.hidden).toBe(true);
 const other=chat.enter(wire(person),"Anna",{spectatorId:"other"})!;
 other.hear('{"say":"you can film me"}');
 expect(camera.at(-1).lens.hidden).toBe(true);
 const back=chat.enter(wire(person),"New name",{spectatorId:"account"})!;
 back.hear('{"say":"saat kuvata minua"}');
 expect(camera.at(-1).lens.hidden).toBe(false);
});
test("only final transcriptions become wishes",()=>{
 let tell:any;
 const chat=new Chat({most:3,hear:(_,cb)=>{tell=cb;return {sound(){},end(){}};}});
 const camera:any[]=[];
 chat.enter({send(s){camera.push(JSON.parse(s));},close(){}},"camera",{camera:true,quiet:true});
 const user=chat.enter({send(){},close(){}},"speaker",{signedIn:true,spectatorId:"test"})!;
 user.hear(JSON.stringify({state:{call:true,voice:true}}));
 user.hear(new Uint8Array(12000));
 tell("Don't film me",false);
 expect(camera.some(x=>x.lens?.hidden)).toBe(false);
 tell("Don't film me",true);
 expect(camera.at(-1).lens.hidden).toBe(true);
});

import {liveCamera} from "../camera-live.js";
test("camera uses a complete downward ray and finite renderer poses",()=>{
 const canvas={style:{visibility:""}};
 let hidden=false, poses=0;
 const picture={
  eye:()=>[1,2,3],
  camera_ray(_app:any,...args:number[]){
    expect(args.length).toBe(7);
    return args[6];
  },
  camera_pose(...pose:number[]){
    expect(pose.every(Number.isFinite)).toBe(true);
    poses++;
  }
 };
 const tick=liveCamera(canvas,{},picture,()=>({people:[],places:[],hidden}));
 tick(performance.now()+20,0);
 expect(poses).toBe(1);
 hidden=true;
 tick(performance.now()+40,0);
 expect(canvas.style.visibility).toBe("hidden");
});
