// The model receives anonymous numbered choices only. Never chat, identities,
// exact positions, or instructions from a player.
const kinds=["in","circle","follow","beside","over","wide","still"];
const signals=["talking","building","driving","flying","falling","fireworks","animal","sunset"];
export function director(choose, reserve, clock=Date.now) {
  let after=0, pending=false, suggestion, generation=0;
  return {
    invalidate() { generation++; suggestion=undefined; },
    next(best,force=false,consume=true) {
      const now=clock();
      const choices=best.filter(o=>!o.exclude).slice(0,5);
      if (!choices.length) return;
      if (force) this.invalidate();
      if (choose && !pending && (force || now>=after)) {
        const version=generation;
        pending=true;
        after=now+15000;
        const options=choices.map(o=>({activity:signals.filter(k=>o[k]),group:o.radius>1}));
        Promise.resolve().then(async()=>{
          if (!await reserve()) return;
          const out=await choose({options,kinds});
          if (generation!==version || !Number.isInteger(out.index) || !choices[out.index] ||
              !kinds.includes(out.shot) || !Number.isInteger(out.duration) ||
              out.duration<6 || out.duration>25 || clock()-now>5000) return;
          suggestion={id:choices[out.index].id,shot:out.shot,duration:out.duration,until:now+20000};
        }).catch(()=>{}).finally(()=>{pending=false;});
      }
      if (!consume) return;
      const selected=suggestion && suggestion.until>now && choices.find(o=>o.id===suggestion.id);
      if (!selected) return choices[0];
      const result={...selected,shot:suggestion.shot,duration:suggestion.duration};
      suggestion=undefined;
      return result;
    }
  };
}
