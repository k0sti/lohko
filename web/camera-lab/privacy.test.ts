import {test, expect} from "bun:test";
import {Chat} from "../chat.ts";
import {liveCamera} from "../camera-live.js";
import { CameraPrivacy } from "../camera-privacy";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join as path } from "node:path";

const fresh=(settings={})=>new Chat({most:8,...settings});
function join(chat,name,details={}) {
  const events=[];
  const inner=chat.enter({send(s){events.push(JSON.parse(s))},close(){}}, name,details);
  return {...inner,events, say(text){inner.hear(JSON.stringify({say:text}))},
          blocked(){return events.filter(e=>e.lens).at(-1).lens.hidden}};
}
const guest=(chat,id)=>join(chat,id,{spectatorId:id,signedIn:true});
const cam=chat=>join(chat,"camera",{camera:true,quiet:true});
test("two opt-outs, name change, disconnected guest and reconnect",()=>{
 const c=fresh(), a=guest(c,"a"), b=guest(c,"b");
 a.say("Camera, don’t film me!");
 const camera=cam(c);
 expect(camera.blocked()).toBe(true);
 b.say("Kamera, älä kuvaa minua!");
 a.say("film me again");
 expect(camera.blocked()).toBe(true);
 b.leave();
 expect(camera.blocked()).toBe(true);
 a.say("you can film me");
 expect(camera.blocked()).toBe(true);
 const b2=join(c,"new",{spectatorId:"b",signedIn:true});
 b2.say("saat kuvata minua");
 expect(camera.blocked()).toBe(false);
});
test("no control feed hides and no camera pose during opt-out",()=>{
 const canvas={style:{}}, seen=[]; let feed;
 const pic={eye:()=>[1,2,3],camera_ray:()=>50,camera_pose:(...p)=>seen.push(p)};
 const paint=liveCamera(canvas,{},pic,()=>feed);
 const tick=()=>paint(performance.now()+20,0);
 tick(); expect(canvas.style.visibility).toBe("hidden");
 feed={people:[],places:[],hidden:false};tick();expect(canvas.style.visibility).toBe("visible");
 feed.hidden=true; tick();expect(canvas.style.visibility).toBe("hidden");expect(seen.length).toBe(1);
 feed=undefined; tick();expect(canvas.style.visibility).toBe("hidden");
});
test("guest without chat can opt out",()=>{
 const c=fresh(), camera=cam(c), g=join(c,"visitor",{quiet:true});
 expect(camera.blocked()).toBe(true);
 g.say("don't film me"); expect(camera.blocked()).toBe(true);
});
test("guest with chat but no stable account can opt out",()=>{
 const c=fresh(), camera=cam(c), g=join(c,"visitor",{quiet:false});
 expect(camera.blocked()).toBe(true);
 g.say("don't film me"); expect(camera.blocked()).toBe(true);
});
test("new world Chat preserves an opt-out",()=>{
 const cameraPrivacy = new CameraPrivacy();
 const c=fresh({cameraPrivacy}), camera=cam(c);
 guest(c,"a").say("don't film me");
 expect(camera.blocked()).toBe(true);
 c.end();
 const reopened=fresh({cameraPrivacy});
 expect(cam(reopened).blocked()).toBe(true);
});
test("a delayed earlier speech approval cannot undo later typed opt-out",()=>{
 let tell;
 const c=fresh({hear:(_,cb)=>{tell=cb;return {sound(){},end(){}}}}), camera=cam(c), a=guest(c,"a");
 a.hear(JSON.stringify({state:{call:true,voice:true}}));
 a.hear(new Uint8Array(12000));
 tell("you can film me",false);
 a.say("don't film me");
 expect(camera.blocked()).toBe(true);
 tell("you can film me",true);
 expect(camera.blocked()).toBe(true);
});
test("a polite opt-out is recognised",()=>{
 const c=fresh(), camera=cam(c), g=guest(c,"g");
 g.say("Camera, please don't film me.");
 expect(camera.blocked()).toBe(true);
});

test("the saved refusal survives a new process and only the owner can release it", () => {
  const folder = mkdtempSync(path(tmpdir(), "camera-refusals-"));
  const file = path(folder, "synthetic.sqlite");
  let store = new CameraPrivacy(file);
  try {
    const first = fresh({cameraPrivacy: store});
    guest(first,"one").hear('{"refuseFilm":true}');
    first.end();
    store.close();
    store = new CameraPrivacy(file);
    const second = fresh({cameraPrivacy: store}), camera = cam(second);
    expect(camera.blocked()).toBe(true);
    guest(second,"two").hear('{"refuseFilm":false}');
    expect(camera.blocked()).toBe(true);
    const same = guest(second,"one");
    expect(same.events[0].refusesFilm).toBe(true);
    same.hear('{"refuseFilm":false}');
    expect(camera.blocked()).toBe(false);
    store.close();
    store = new CameraPrivacy(file);
    expect(store.blocked).toBe(false);
  } finally { store.close(); rmSync(folder,{recursive:true,force:true}); }
});

test("a missing or stale control channel cannot expose the game", () => {
  const c = fresh({covered: has => has("game", "one")}), camera = cam(c);
  expect(camera.blocked()).toBe(true);
  join(c,"other",{spectatorId:"two",game:"game",controls:true});
  join(c,"old",{spectatorId:"one",game:"game"});
  expect(camera.blocked()).toBe(true);
  const a = join(c,"new",{spectatorId:"one",game:"game",controls:true});
  expect(camera.blocked()).toBe(false);
  a.leave();
  expect(camera.blocked()).toBe(true);
  const canvas = {style:{visibility:"visible"}};
  liveCamera(canvas,{}, {},()=>({hidden:false,expires:100}))(101,0);
  expect(canvas.style.visibility).toBe("hidden");
});

test("the button overrides guest chat throttling and sends no words to bystanders", () => {
  const c = fresh({cameraPrivacy:new CameraPrivacy()}), camera=cam(c);
  const a=guest(c,"one"), b=guest(c,"two");
  for(let i=0;i<15;i++) a.say("hello");
  const count = b.events.length;
  a.hear('{"refuseFilm":true}');
  expect(camera.blocked()).toBe(true);
  expect(b.events.length).toBe(count);
  expect(a.events.findLast(e => "refusesFilm" in e).refusesFilm).toBe(true);
});

test("storage errors keep the camera blocked even after a request to resume", () => {
  const folder = mkdtempSync(path(tmpdir(), "camera-storage-test-"));
  // A directory cannot be opened as an SQLite file.
  const privacy = new CameraPrivacy(folder);
  try {
    const room = fresh({cameraPrivacy:privacy});
    const camera = cam(room);
    expect(camera.blocked()).toBe(true);
    guest(room,"one").say("you can film me");
    expect(camera.blocked()).toBe(true);
  } finally { privacy.close(); rmSync(folder,{recursive:true,force:true}); }
});

test("the camera never hears calls, guest transcripts, guide speech or activities", () => {
  const grants = [];
  let transcript;
  const room = fresh({
    cameraPrivacy: new CameraPrivacy(),
    token: id => { grants.push(id); return {address:"", token:"fixture"}; },
    hear: (_, tell) => { transcript = tell; return {sound(){}, end(){}}; },
  });
  const a = guest(room, "guest"), b = guest(room, "listener");
  a.say("Earlier message");
  const camera = join(room, "Camera", {camera:true, spectatorId:"camera"});
  expect(camera.events[0]).toMatchObject({quiet:true, past:[], hears:false});
  expect(camera.blocked()).toBe(false);
  const call = JSON.stringify({state:{call:true, voice:true}});
  camera.hear(call);
  a.hear(call);
  expect(grants).toEqual([a.events[0].you]);
  a.hear(JSON.stringify({to:camera.events[0].you, signal:"fixture"}));
  a.hear(new Uint8Array(12000));
  transcript("Private speech", true);
  expect(b.events.some(e => e.heard?.text === "Private speech")).toBe(true);
  const guide = join(room, "Guide (AI)", {keyed:true});
  // A chat key alone cannot identify the guest for a saved filming preference.
  expect(camera.blocked()).toBe(true);
  guide.hear(JSON.stringify({state:{player:4, status:"🤖"}}));
  guide.say("/status fi route");
  guide.say("Moi!");
  expect(b.events.some(e => e.activity === "🗺️ Etsin reittiä")).toBe(true);
  expect(b.events.some(e => e.localVoice && e.said.text === "Moi!")).toBe(true);
  a.hear('{"refuseFilm":true}');
  guide.leave();
  expect(camera.blocked()).toBe(true);
  a.hear('{"refuseFilm":false}');
  expect(camera.blocked()).toBe(false);
  a.say("Private message");
  expect(b.events.some(e => e.said?.text === "Private message")).toBe(true);
  for (const e of camera.events)
    expect(e.live || e.signal || e.heard || e.said || e.localVoice || e.activity).toBeFalsy();
});
test("a camera that films everyone offers no refusal, and says so",()=>{
 const cameraPrivacy = new CameraPrivacy(); cameraPrivacy.set("a", true);
 const c=fresh({cameraPrivacy, filmsAll:true, covered:()=>false}), a=guest(c,"a"), camera=cam(c);
 join(c,"visitor",{quiet:false});
 expect(camera.blocked()).toBe(false);
 expect(a.events[0].refusesFilm).toBeUndefined();
 a.say("don't film me");
 expect(a.events.at(-1).said.text).toContain("Refusing isn't possible now");
 a.hear(JSON.stringify({refuseFilm:true}));
 expect(camera.blocked()).toBe(false);
 expect(cameraPrivacy.refuses("a")).toBe(true);
});
