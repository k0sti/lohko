import { chromium } from "playwright-core";
const build=await Bun.build({entrypoints:[import.meta.dir+"/scene.js"],target:"browser"});
if(!build.success) throw build.logs[0];
const browser=await chromium.launch({executablePath:Bun.which("chromium")!,
 env:{HOME:"/tmp/camera-home",XDG_CONFIG_HOME:"/tmp/camera-home",PATH:process.env.PATH,FONTCONFIG_FILE:process.env.FONTCONFIG_FILE},args:["--use-angle=swiftshader","--enable-unsafe-swiftshader"]});
try {
 const page=await browser.newPage();
 await page.addScriptTag({content:await build.outputs[0].text()});
 const fps=24;
 const movie=Bun.spawn(["ffmpeg","-v","error","-y","-f","image2pipe","-framerate",String(fps),"-c:v","mjpeg","-i","-",
   "-threads","2","-c:v","libx264","-preset","veryfast","-pix_fmt","yuv420p","-b:v","940k","-maxrate","1100k",
   "-bufsize","1800k","-movflags","+faststart",process.argv[2]],{stdin:"pipe",stderr:"inherit"});
 for(let i=0;i<60*fps;i++){
   const jpg=await page.evaluate(([n,f])=>(window as any).frame(n,f),[i,fps]);
   movie.stdin.write(Buffer.from(jpg,"base64"));
   await movie.stdin.flush();
   if(i%120===0)console.log(i/fps);
 }
 await movie.stdin.end();
 if(await movie.exited)throw Error("Video encoding failed");
} finally {await browser.close();}
