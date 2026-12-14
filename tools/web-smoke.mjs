import fs from "node:fs";
const dist = process.argv[2];
const { default: Module } = await import(dist + "/manifold.js");
const m = await Module({ locateFile: (p) => dist + "/" + p, wasmBinary: fs.readFileSync(dist + "/manifold.wasm") });
m.setup();
globalThis.__manifold = m;
const app = await import(dist + "/mold_app.js");
await app.default({ module_or_path: fs.readFileSync(dist + "/mold_app_bg.wasm") });
const enc = new TextEncoder();
function varint(n){const o=[];n=BigInt(n);do{let b=Number(n&0x7fn);n>>=7n;if(n)b|=0x80;o.push(b)}while(n);return o}
function str(s){const b=[...enc.encode(s)];return [...varint(b.length),...b]}
function req(id,key,sample,material,printer,pm,kind){
  return new Uint8Array([...varint(id),...varint(key),
    ...(sample?[1,...varint(1),...str(sample)]:[0]),
    ...str(material),...str(printer),...str(pm),
    ...(kind?[1,...str(kind)]:[0]), 0]); // last: no hand-set sizes
}
function head(out){ // decode id, key, error option, model_name
  let i=0;const rv=()=>{let r=0n,s=0n,b;do{b=out[i++];r|=BigInt(b&0x7f)<<s;s+=7n}while(b&0x80);return r};
  const rs=()=>{const n=Number(rv());const s=new TextDecoder().decode(out.slice(i,i+n));i+=n;return s};
  const id=rv(),key=rv();const err=out[i++]?rs():null;const name=rs();return {id,key,err,name,bytes:out.length};
}
for (const [sample, kind] of ["block","contoured","shell","multipart","openface","pourbox","mother"].map(k=>["pawn",k]).concat([["hand","mother"],["hollow_ball","block"]])) {
  const t=Date.now();
  const out = app.run_job(req(1,1+Math.floor(Math.random()*1e6),sample,"silicone_tin","bambu_x1","pla",kind));
  const h=head(out); const txt=new TextDecoder("latin1").decode(out);
  const me = /mold_error|not|fail|error/i.test("")?"":"";
  const strs=(txt.match(/[ -~]{12,}/g)||[]).filter(s=>/[a-z] [a-z]/.test(s)).slice(-3);
  console.log(sample, kind, strs.join(" | ").slice(0,200), JSON.stringify(h, (k,v)=>typeof v==="bigint"?Number(v):v), (Date.now()-t)+"ms");
}
