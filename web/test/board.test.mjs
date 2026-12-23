import { groupActivity } from '../src/lib/activity.js';
import * as B from '../src/lib/board.js';
import assert from 'node:assert';
const T=1798030000; let id=0;
const c=(name,stack,state='running',status='Up 2 days')=>({name,stack,state,status});
const app=(k)=>[c(k+'-website',k),c(k+'-webapi',k),c(k+'-db-deploy',k,'exited','Exited (0) 9 minutes ago')];
const nodes=[{name:'atlas',connected:true,containers:[...app('tabula'),...app('ludex'),c('camada','websites','exited','Exited (0) 5 minutes ago'),c('portfolio','websites'),c('alloy','monitoring'),c('portainer',null),c('loki','monitoring','running','Up 3 min (unhealthy)'),c('romm','romm','exited','Exited (1) 2 hours ago')]},{name:'prometheus',connected:true,containers:[c('alloy','monitoring-nas'),c('jellyfin','media'),c('portainer_agent',null)]}];
const ev=(dt,text,node='atlas',actor=null,kind='ok')=>({id:++id,ts:T+dt,node,kind,text,actor});
const seq=[ev(0,'rodas opened a shell on atlas','atlas','rodas'),ev(20,'rodas opened a shell on prometheus','prometheus','rodas'),
 ev(100,'new container camada'),ev(101,'camada started'),
 ev(400,'ludex-db-deploy started'),ev(405,'ludex-db-deploy stopped'),ev(406,'ludex-webapi started'),ev(407,'ludex-website started'),
 ev(500,'tabula-db-deploy started'),ev(505,'tabula-db-deploy stopped'),ev(506,'tabula-webapi started'),
 ev(900,'rodas ran restart on jellyfin','prometheus','rodas','action'),ev(901,'jellyfin stopped','prometheus'),ev(903,'jellyfin started','prometheus'),
 ev(1500,'camada stopped'),ev(2500,'prometheus disconnected','prometheus'),ev(2520,'prometheus connected (agent v0.8.0)','prometheus'),
 ev(3000,'Jellyfin stopped responding','prometheus',null,'error')];
const g=groupActivity(seq.reverse(),nodes,[{container:'ludex',name:'Ludex',node:'atlas'}]);
assert.deepEqual(g.map((x) => x.text), ['Jellyfin stopped responding', 'prometheus reconnected', 'camada stopped', 'rodas ran restart on jellyfin', 'Ludex and tabula started', 'camada deployed', 'rodas opened 2 shells']);
const S=(o)=>({id:++id,kind:'service',url:'',status:'up',state:'running',...o});
const cards=B.mergeCards([S({name:'Alloy',node:'atlas',container:'alloy'}),S({name:'Alloy',node:'prometheus',container:'alloy'}),S({name:'Portainer Agent',node:'prometheus',container:'portainer_agent'}),S({name:'Portainer',node:'atlas',container:'portainer'}),S({name:'Loki',node:'atlas',container:'loki'}),S({name:'Tabula',node:'atlas',container:'tabula'}),S({name:'RomM',node:'atlas',container:'romm'}),S({name:'Camada',node:'atlas',container:'camada'}),S({name:'Holo',node:'atlas',container:'holo'}),S({name:'Proxmox',node:'atlas',container:null,state:null})],nodes);
assert.equal(cards.length,8);
const state = (n) => cards.find((c) => c.name === n);
assert.equal(state('Tabula').cls, 'ok'); // a finished db-deploy is not a problem
assert.deepEqual(state('Alloy').nodes, ['atlas', 'prometheus']);
assert.equal(state('Loki').cls, 'bad');
assert.equal(state('RomM').cls, 'bad'); // exit 1 is a crash, not "off"
assert.equal(state('Camada').cls, 'off');
assert.deepEqual(B.stackState({ name: 'websites', containers: nodes[0].containers.filter((c) => c.stack === 'websites') }).problems, [{ cls: 'warn', text: 'camada is stopped' }]);
// A disk warning repeated after each restart, and nodes coming back with an Othrys update.
const again = groupActivity([ev(0, '/volume2 on prometheus is 94% full', 'prometheus', null, 'warn'), ev(600, 'othrys-hub was recreated (new image?)'), ev(605, 'atlas connected (agent v0.8.1)'), ev(606, 'prometheus connected (agent v0.7.3)', 'prometheus'), ev(660, '/volume2 on prometheus is 94% full', 'prometheus', null, 'warn')].reverse(), [], []);
assert.deepEqual(again.map((x) => `${x.text} ${x.items.length}`), ['/volume2 on prometheus is 94% full 2', 'othrys-hub updated 3']);
console.log('ok');
