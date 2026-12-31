// No game, accounts, display capture, microphone or network. Render a solid colour in
// a disposable headless browser, then round-trip the synthetic frames through H.264.
import { chromium, type Page } from "playwright-core";
import { Chat } from "../chat";
import { CameraPrivacy } from "../camera-privacy";
import { strict as assert } from "node:assert";
import { join } from "node:path";

const browser = await chromium.launch({executablePath: Bun.which("chromium")!, headless:true,
  args:["--disable-background-networking", "--disable-gpu"]});
try {
  const width = 320, height = 180;
  const context = await browser.newContext({viewport:{width,height}, offline:true});
  const source = async (name:string) => Bun.file(join(import.meta.dir,"..", name)).text();
  const scripts = new Map<string,string>();
  for (const name of ["chat.js","camera-live.js","camera-pilot.js","camera-director.js"])
    scripts.set("/"+name, await source(name));
  await context.route("**/*", route => {
    const url = new URL(route.request().url());
    const body = scripts.get(url.pathname);
    if(url.origin !== "https://fixture.invalid") return route.abort();
    if(body) return route.fulfill({contentType:"text/javascript",body});
    if(url.pathname !== "/") return route.abort();
    return route.fulfill({contentType:"text/html",body:
      '<body style="background:magenta"><canvas id="picture" width="320" height="180"></canvas></body>'});
  });
  const room = new Chat({most:4, cameraPrivacy:new CameraPrivacy()});
  async function tab(camera:boolean) {
    const page = await context.newPage();
    page.on("pageerror", e => { throw e; });
    await page.goto("https://fixture.invalid/");
    const queue:string[] = [];
    const participant = room.enter({send(s){queue.push(s)}, close(){}},camera?"Camera":"Guest",
      {camera, quiet:camera, signedIn:!camera, spectatorId:camera?"camera":"guest"})!;
    await page.evaluate(async () => {
      const w:any=window;
      w.sent=[];
      w.WebSocket=class {
        static OPEN=1;
        readyState=1;
        constructor() { w.mock=this; }
        send(s:string) { w.sent.push(s); }
      };
      const path="/chat.js";
      w.ui=await import(path);
      const tabs={all:[], add(t:any){if(t.id==="people")document.body.append(t.element)},remove(){},pushed(){}};
      w.ui.chat({tabs}).enter(()=>"synthetic","fixture","Guest","test");
      w.mock.onopen();
    });
    async function flush() {
      const events=queue.splice(0);
      await page.evaluate(list=>{for(const data of list)(window as any).mock.onmessage({data});},events);
    }
    await flush();
    return {page,participant,flush};
  }
  const guest=await tab(false), camera=await tab(true);
  await guest.flush();
  const page=camera.page;
  await page.evaluate(async()=>{
    const w:any=window, canvas=document.querySelector("canvas")!;
    const path="/camera-live.js";
    const {liveCamera}=await import(path);
    const picture={eye:()=>[1,2,3],camera_ray:()=>50,camera_pose(){}};
    const ctx=canvas.getContext("2d")!;
    ctx.fillStyle="lime";ctx.fillRect(0,0,320,180);
    w.tick=liveCamera(canvas,{},picture,()=>w.ui.cameraFeed && {...w.ui.cameraFeed,people:[],places:[]});
    await canvas.requestFullscreen();
  });
  async function frame() {
    await camera.flush();
    await page.evaluate(()=>{(window as any).tick(performance.now(),0);});
    assert.equal(await page.evaluate(()=>document.fullscreenElement?.id),"picture");
    return page.screenshot();
  }
  async function press(page:Page, label:string, blocked:boolean) {
    await page.getByRole("button",{name:label,exact:true}).click({timeout:3000});
    const message = await page.evaluate(()=>(window as any).sent.at(-1));
    assert.deepEqual(JSON.parse(message),{refuseFilm:blocked});
    guest.participant.hear(message);
    await guest.flush();
  }
  const frames=[await frame()];
  await press(guest.page,"Don't film me",true);
  frames.push(await frame());
  await press(guest.page,"Filming blocked · Allow filming again",false);
  frames.push(await frame());
  await page.evaluate(()=>(window as any).mock.onclose());
  frames.push(await frame());

  function ffmpeg(args:string[],input:Uint8Array) {
    const r=Bun.spawnSync(["ffmpeg","-v","error","-nostdin",...args],{stdin:input,stdout:"pipe",stderr:"pipe"});
    assert.equal(r.exitCode,0,r.stderr.toString());
    return r.stdout;
  }
  const encoded=ffmpeg(["-f","image2pipe","-c:v","png","-i","pipe:0","-c:v","libx264","-pix_fmt","yuv420p","-f","h264","pipe:1"],Buffer.concat(frames));
  const decoded=ffmpeg(["-f","h264","-i","pipe:0","-pix_fmt","rgb24","-f","rawvideo","pipe:1"],encoded);
  const bytes=width*height*3;
  assert.equal(decoded.length,bytes*4);
  for (const i of [0,1,2,3]) {
    const frame=decoded.subarray(i*bytes,(i+1)*bytes);
    console.log("Frame",i,"first RGB", [...frame.slice(0,3)], "center", [...frame.slice(bytes/2,bytes/2+3)],"max", frame.reduce((a,b)=>Math.max(a,b),0));
    if (i%2) assert(frame.every(x=>x<=4),"Nonblack frame "+i);
    else assert(frame.every((x,j)=>j%3===1 ? x>245 : x<10),"Missing synthetic picture "+i);
  }
  console.log("H.264 decoded: green, blocked black, restored green, disconnected black");
} finally { await browser.close(); }
