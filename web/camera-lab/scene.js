import * as T from "three";
import { Pilot } from "../camera-pilot.js";

const renderer=new T.WebGLRenderer({antialias:true,preserveDrawingBuffer:true});
renderer.setSize(960,540);
document.body.appendChild(renderer.domElement);
const scene=new T.Scene(), camera=new T.PerspectiveCamera(50,16/9,.1,140);
const pilot=new Pilot();
scene.background=new T.Color(0xffc7a6);
scene.fog=new T.FogExp2(0xffceb2,.022);
const sun=new T.DirectionalLight(0xffdfb1,2.1);
sun.position.set(-6,8,4);
scene.add(sun,new T.HemisphereLight(0xfff0f0,0x9396c4,1.8));
let seed=314;
const random=()=>((seed=seed*16807%2147483647)/2147483647);
const group=(x,y,z,parent=scene)=>{
  const g=new T.Group(); g.position.set(x,y,z); parent.add(g); return g;
};
const geometry=new T.BoxGeometry(), mats=new Map(), landscape=group(0,0,0);
function box(x,y,z,w,h,d,color,parent=landscape) {
  if(!mats.has(color)) mats.set(color,new T.MeshLambertMaterial({color}));
  const m=new T.Mesh(geometry,mats.get(color));
  m.scale.set(w,h,d); m.position.set(x,y,z); parent.add(m); return m;
}
const snow=0xdce9f5, navy=0x203353, light=0xffd469, teal=0x26978b, red=0xd44b42;
const walls=[];
function house(x,z,color) {
  walls.push([x,z,2.7,2.7,6]);
  box(x,1.7,z,4.6,3.4,4,color);
  box(x,.98,z+2,1.1,2,0.12,navy);
  for(const s of [-1,1]) {
    box(x+1.4*s,1.6,z+2,1.08,1.28,.14,navy);
    box(x+1.4*s,1.6,z+2.1,.88,1,.08,light);
    box(x+1.4*s,1.6,z+2.17,.08,1,.08,color);
    box(x+2.32*s,1.6,z,.11,1.2,1.4,light);
  }
  for(let i=0;i<5;i++){
    box(x,3.35+i*.4,z,5.3-i,.5,4.9,navy);
    box(x,3.62+i*.4,z,5.35-i,.16,5,snow);
  }
  box(x+1.5,4.9,z-1,.55,2,.56,0x833e3a);
}
function fir(x,z,h) {
  walls.push([x,z,h*.23,h*.23,h+.4]);
  box(x,h*.22,z,.34,h*.44,.34,0x704738);
  for(let i=0;i<3;i++){
    let w=h*(.47-i*.13);
    box(x,h*(.42+.2*i),z,w,h*.28,w,0x205354);
    box(x,h*(.55+.2*i),z,w+.08,h*.08,w+.08,snow);
  }
}
box(0,-.55,0,180,1,160,0xc0d4e4);
box(0,-.016,1,75,.04,5,0xa0baca);
for(let i=0;i<12;i++){
  const h=7+random()*19;
  for(let j=0;j<5;j++) box(-60+i*11,h*j*.18,-50,21-j*4,h*.3,18,j>2?snow:0x76859b);
}
for(let i=0;i<150;i++){
  const x=random()*100-50,z=-16-random()*26;
  fir(x,z,3+random()*7);
}
for(let i=-4;i<=4;i++){
  house(i*8,-9,[teal,0xba5946,0xe39c4a,0x577897][(i+4)%4]);
  fir(i*8+4,-8,3+random()*3);
}
for(let i=-7;i<=7;i++){
  box(i*4,.02,3.6,3.7,.1,.4,snow);
  box(i*4,.02,-1.6,3.7,.1,.4,snow);
  if(i%2===0) {
    box(i*4,1.55,-2,.12,3,.12,navy);
    box(i*4,3,-2,.46,.66,.46,light);
    box(i*4,3.4,-2,.66,.2,.66,navy);
  }
}
for(let i=0;i<65;i++) {
  const x=i*.8-25.6;
  box(x,4.7+.55*Math.cos(x*.78),-4,.18,.23,.18,[red,light,teal][i%3]);
}
for(let i=0;i<200;i++){
  const x=random()*70-35,z=4+random()*15;
  box(x,-.02,z,random()*2,.1,random()*1.3,snow);
}
// Batch static geometry by material.
for(const material of mats.values()){
  const all=landscape.children.filter(m=>m.material===material);
  const batch=new T.InstancedMesh(geometry,material,all.length);
  all.forEach((m,i)=>{m.updateMatrix();batch.setMatrixAt(i,m.matrix);});
  scene.add(batch);
}
scene.remove(landscape);
function figure(x,z,c) {
  const g=group(x,0,z);
  for(const i of [-1,1]){
    box(i*.17,.26,0,.24,.52,.32,navy,g);
    box(i*.4,.86,0,.18,.6,.25,c,g);
    box(i*.4,.53,0,.19,.2,.23,navy,g);
  }
  box(0,.82,0,.62,.75,.48,c,g);
  box(0,1.19,0,.68,.15,.55,light,g);
  box(0,1.52,0,.57,.53,.52,0xf5bd90,g);
  for(const i of [-1,1]) box(i*.13,1.55,.27,.065,.09,.04,navy,g);
  box(0,1.83,0,.72,.24,.66,c,g); box(0,2.03,0,.22,.2,.22,snow,g);
  return g;
}
const friends=[figure(-9,0,red),figure(-7,.9,teal),figure(-5,0,0x6e5bb6)];
const builder=figure(10,0,red);
const blocks=Array.from({length:16},(_,i)=>box(11.25+i%4*.67,.33+Math.floor(i/4)*.66,0,.65,.65,.65,i%3?0xf9be5e:teal,scene));
const car=group(0,0,2.4);
box(0,.68,0,3,.64,1.35,red,car);box(-.15,1.2,0,1.76,.66,1.15,navy,car);
box(-.15,1.59,0,1.9,.16,1.25,snow,car);
for(const s of [-1,1]){
  box(1.48,.8,s*.44,.12,.25,.25,light,car);
  for(const x of [-1,1])box(x,.4,s*.66,.74,.74,.26,navy,car);
}
const deer=group(5,0,.3);
box(0,.78,0,1.3,.55,.55,0x995137,deer);box(.6,1.29,0,.48,.75,.41,0xad6d43,deer);
for(const i of [-1,1]){
  box(.6,1.83,i*.14,.12,.52,.1,navy,deer);
  for(const j of [-1,1])box(j*.47,.35,i*.18,.12,.72,.12,0x562e2a,deer);
}
const burst=Array.from({length:90},(_,i)=>box(0,0,0,.34,.34,.34,[0xff5863,light,0x50fadb][i%3],scene));
const flakes=new T.BufferGeometry();
const spots=Float32Array.from({length:1800},(_,i)=>i%3===1?random()*19:random()*60-30);
flakes.setAttribute("position",new T.BufferAttribute(spots,3));
const snowing=new T.Points(flakes,new T.PointsMaterial({color:0xffffff,size:.055}));
scene.add(snowing);
const world={
  clear(p) {
    const [x,y,z]=p;
    let floor=.75;
    for(const [a,b,w,d,h] of walls) if(Math.abs(x-a)<w+.4 && Math.abs(z-b)<d+.4) floor=Math.max(floor,h+.5);
    return [x,Math.max(floor,y),z];
  },
  blocked(a,b){
    for(let i=1;i<20;i++){
      const p=a.map((x,k)=>x+(b[k]-x)*i/20);
      if(this.clear(p)[1]>p[1]+.2) return true;
    }
    return false;
  }
};
window.frame=(n,fps)=>{
  const t=n/fps;
  const x=-13+Math.max(0,Math.min(31,(t-17)*1.46));
  car.position.x=x;
  friends.forEach((g,i)=>{g.rotation.y=(1-i)*.8+.15*Math.sin(t+i);g.position.y=.05*Math.max(0,Math.sin(t*3+i));});
  blocks.forEach((m,i)=>m.visible=t>40+i*.55);
  builder.rotation.y=1+.22*Math.sin(t*4);
  deer.position.x=5+Math.sin(t*.6)*1.5;
  deer.position.y=.18*Math.abs(Math.sin(t*3));
  snowing.position.y=-t*.15;
  const dusk=Math.min(1,Math.max(0,(t-43)/10));
  scene.background.set(0xffc7a6).lerp(new T.Color(0x243363),dusk);
  scene.fog.color.copy(scene.background);
  sun.intensity=2.1-dusk*1.6;
  burst.forEach((m,i)=>{
    const phase=(t+i%3)*1.1%3, a=i*2.39996, r=phase*2.8;
    m.visible=t>=49 && phase<2.35;
    m.position.set(8+(i%3)*6+r*Math.cos(a),12+r*Math.sin(a)-phase*phase*.85,-6+Math.sin(i)*phase);
  });
  const items=[
    {id:"sky",sunset:t<10,p:[-8,2,-3],shot:"still"},
    ...friends.map((g,i)=>({id:i,p:[g.position.x,1,g.position.z],person:true,talking:t>=10&&t<20&&i===1,angle:-.95})),
    {id:"drive",p:[x,1,2.4],driving:t>=20&&t<30,v:[1.46,0,0],shot:"beside"},
    {id:"deer",p:[deer.position.x,1,.3],animal:t>=30&&t<40,shot:"over"},
    {id:"make",p:[10,1,0],person:true,building:t>=40&&t<50},
    {id:"skyline",p:[14,7,-5],fireworks:t>=50}
  ];
  const view=pilot.frame(t,1/fps,items,world);
  camera.position.fromArray(view.position);camera.lookAt(...view.target);camera.fov=view.fov;camera.updateProjectionMatrix();
  renderer.render(scene,camera);
  return renderer.domElement.toDataURL("image/jpeg",.9).split(",")[1];
};
