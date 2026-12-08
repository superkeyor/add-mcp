import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
const platforms={}; let upstream;
for(const os of ['darwin','windows','linux']){
    const result=JSON.parse(readFileSync('probe-'+os+'.json'));
    assert.equal(result.os,os); upstream ??= result.version; assert.equal(upstream,result.version);
    assert(Object.values(result.clients).some(c=>c.path),'No verified clients for '+os);
    platforms[os]=result.clients;
}
const bytes=JSON.stringify({schema:1,upstream,platforms},null,2)+'\n';
const digest=crypto.createHash('sha256').update(bytes).digest('hex');
mkdirSync('snapshots',{recursive:true});
writeFileSync('snapshots/'+digest+'.json',bytes);
writeFileSync('clients.json',bytes);
writeFileSync('latest.json',JSON.stringify({schema:1,upstream,sha256:digest},null,2)+'\n');
