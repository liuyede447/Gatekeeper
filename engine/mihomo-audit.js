const fs = require('fs');
const http = require('http');
const path = require('path');
const settings = JSON.parse(fs.readFileSync(path.join(__dirname,'controller-settings.json'),'utf8').replace(/^\uFEFF/,''));
let pipe=settings.pipe;
try { const live=fs.readdirSync('\\\\.\\pipe\\').filter(x=>x.startsWith('verge-mihomo-production-'));if(live.length===1)pipe='\\\\.\\pipe\\'+live[0]; } catch {}
function request(route) { return new Promise((resolve,reject)=>{
 const headers={Host:'localhost',Connection:'close'};
 if(settings.secret)headers.Authorization='Bearer '+settings.secret;
 const req=http.get({socketPath:pipe,path:route,headers},res=>{
  let text='';res.on('data',c=>text+=c);res.on('end',()=>{
   if(res.statusCode!==200)return reject(new Error('CONTROLLER_HTTP_'+res.statusCode));
   try{resolve(JSON.parse(text))}catch{reject(new Error('INVALID_RESPONSE'))}
  });
 });
 req.setTimeout(3500,()=>req.destroy(new Error('CONTROLLER_TIMEOUT')));
 req.on('error',reject);
});}
Promise.all([request('/rules'),request('/configs')]).then(([ruleSet,config])=>{
 const rules=ruleSet.rules||[];
 const required=[['Process','claude.exe'],['Domain','stun.chat.bilibili.com'],['DomainSuffix','claude.ai'],['DomainSuffix','anthropic.com']];
 const prefix=rules.slice(0,20);
 const pinned=prefix.length===20&&prefix.every(r=>r.proxy===settings.group&&!r.extra?.disabled)&&required.every(([type,payload])=>prefix.some(r=>(type==='Process'?r.type.startsWith('Process'):r.type===type)&&r.payload.toLowerCase()===payload));
 process.stdout.write(JSON.stringify({reachable:true,pinned,tun:config.tun?.enable===true,device:config.tun?.device||'',port:Number(config['mixed-port']||config.port||0),mode:config.mode}));
}).catch(()=>{process.stdout.write(JSON.stringify({reachable:false,pinned:false}));process.exitCode=1;});
