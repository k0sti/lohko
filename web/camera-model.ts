import {Database} from "bun:sqlite";

// Only a list of anonymous activity flags goes to a private, local model.
// The launcher debits the upper bound before inference, including failures.
export function model(cfg: {name:string; port:number; dailyCents:number; maximumCentsPerCall:number},
  ledger:string, request=fetch) {
  const {name,port,dailyCents,maximumCentsPerCall:cost}=cfg;
  if (!name || !Number.isInteger(port) || port<1 || port>65535 ||
      !Number.isInteger(dailyCents) || dailyCents<1 || dailyCents>200 ||
      !Number.isInteger(cost) || cost<1 || cost>dailyCents) return;
  const db=new Database(ledger);
  db.exec("CREATE TABLE IF NOT EXISTS calls(day TEXT PRIMARY KEY, spent INTEGER)");
  const reserve=db.query(`INSERT INTO calls VALUES (date('now'), ?)
    ON CONFLICT(day) DO UPDATE SET spent=spent+excluded.spent WHERE spent+excluded.spent<=?`);
  const flags=new Set(["talking","building","driving","flying","falling","fireworks","animal","sunset"]);
  let next=0;
  return async (data:any)=>{
    if (Date.now()<next || !Array.isArray(data?.options) || !data.options.length || data.options.length>5) return;
    const options=data.options.map((o:any)=>({group:o.group===true,activity:[...flags].filter(k=>Array.isArray(o.activity)&&o.activity.includes(k))}));
    next=Date.now()+10000;
    if (!reserve.run(cost,dailyCents).changes) return;
    const response=await request("http://127.0.0.1:"+port+"/v1/chat/completions",{
      method:"POST",redirect:"error",signal:AbortSignal.timeout(4200),
      headers:{"Content-Type":"application/json"},
      body:JSON.stringify({model:name,max_tokens:60,messages:[
        {role:"system",content:"Choose an interesting camera shot. Return only JSON with index (zero-based), shot (in, circle, follow, beside, over, wide or still), duration (integer seconds 6-25)."},
        {role:"user",content:JSON.stringify(options)}
      ]})
    });
    if(!response.ok)return;
    const {index,shot,duration}=JSON.parse((await response.json()).choices[0].message.content);
    if(!Number.isInteger(index)||index<0||index>=options.length||!Number.isInteger(duration)||duration<6||duration>25||
        !["in","circle","follow","beside","over","wide","still"].includes(shot)) return;
    return {index,shot,duration};
  };
}
