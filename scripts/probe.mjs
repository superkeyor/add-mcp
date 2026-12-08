import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync, readFileSync, writeFileSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
const upstream = createRequire(require.resolve('add-mcp/package.json'));
const toml = upstream('@iarna/toml'), yaml = upstream('yaml'), jsonc = upstream('jsonc-parser');
const cli = require.resolve('add-mcp/package.json').replace(/package\.json$/, 'dist/index.js');
const reviewed = JSON.parse(readFileSync(new URL('../reviewed.json', import.meta.url)));
const home = mkdtempSync(path.join(tmpdir(), 'catalog-probe-'));
Object.assign(process.env, {HOME:home, USERPROFILE:home, XDG_CONFIG_HOME:path.join(home,'.config'),
    APPDATA:path.join(home,'AppData','Roaming'), LOCALAPPDATA:path.join(home,'AppData','Local'), CI:'1'});
for (const item of Object.values(reviewed)) if (item.override) delete process.env[item.override];
const { agents } = await import('add-mcp');
const os = {darwin:'darwin',win32:'windows',linux:'linux'}[process.platform];
const clients = {};
const previous = JSON.parse(readFileSync(new URL('../clients.json', import.meta.url))).platforms[os];
function install(id,name) {
    execFileSync(process.execPath,[cli,'catalog-command catalog-argument','-g','-a',id,'-n',name,'-y'],{cwd:home,stdio:'pipe',timeout:20000});
}
function parse(file,format) {
    const text = readFileSync(file,'utf8');
    if (format==='toml') return toml.parse(text);
    if (format.startsWith('yaml')) return yaml.parse(text);
    const errors=[]; const data=jsonc.parse(text,errors,{allowTrailingComma:true}); assert.equal(errors.length,0); return data;
}
for (const [id,agent] of Object.entries(agents)) {
    // The deprecated Local harness uses editor-managed settings.
    if (id === 'vscode') continue;
    const rule=reviewed[id] ?? {};
    const item=clients[id]={label:id === 'github-copilot-cli' ? 'GitHub Copilot (VS Code and CLI)' : agent.displayName};
    try {
        if (!reviewed[id]) {
            assert(!agent.resolveConfigPath, 'Dynamic config resolution needs review');
            assert(!agent.displayName.toLowerCase().includes('extension'), 'Extension mapping needs review');
            assert(!await agent.detectGlobalInstall(), 'Ambiguous detection in empty fixture');
        }
        const resolve=()=>agent.resolveConfigPath?.(agent,{local:false,cwd:home}) ?? agent.configPath;
        const file=resolve();
        const rel=path.relative(home,file).split(path.sep).join('/');
        assert(!rel.startsWith('..') && !path.isAbsolute(rel),'Destination outside fixture');
        assert(['json','toml','yaml-1.1'].includes(agent.format),'Unknown writer');
        assert(['mcpServers','mcp_servers','mcp','servers'].includes(agent.configKey),'Unknown key');
        install(id,'existing'); install(id,'catalog-test');
        const values=parse(file,agent.format);
        const entry=values[agent.configKey]['catalog-test'];
        const shapes = {copilot:{type:'stdio',command:'catalog-command',args:['catalog-argument'],tools:['*']},
            standard:{command:'catalog-command',args:['catalog-argument']},
            kimi:{transport:'stdio',command:'catalog-command',args:['catalog-argument']},
            opencode:{type:'local',command:['catalog-command','catalog-argument'],environment:{},enabled:true}};
        const shape=Object.keys(shapes).find(k=>{try{assert.deepEqual(entry,shapes[k]);return true}catch{return false}});
        assert(shape,'Unrecognized entry shape');
        if (!reviewed[id]) assert(await agent.detectGlobalInstall(),'No verified installation signal'); assert.deepEqual(entry,values[agent.configKey].existing);
        install(id,'catalog-test'); assert.deepEqual(parse(file,agent.format),values);
        if(rule.resolver==='opencode'){
            const alt=file.slice(0,-1);
            const fs=await import('node:fs'); fs.renameSync(file,alt);
            writeFileSync(alt,'{"mcp":{"servers":{}}}');install(id,'catalog-test');
            const native=parse(alt,'json').mcp.servers['catalog-test'];
            assert.equal(native.command[0],'catalog-command');assert(!('enabled' in native));
        }
        if(rule.resolver==='hermes'){
            const root=path.dirname(file);writeFileSync(path.join(root,'active_profile'),'lab');
            install(id,'catalog-test');assert(existsSync(path.join(root,'profiles','lab','config.yaml')));
        }
        if (rule.override) {
            const override=path.join(home,'overrides',id);
            process.env[rule.override]=override;
            try {
                install(id,'override-test');
                assert(existsSync(path.join(override,path.basename(file))),'Override destination needs review');
            } finally {delete process.env[rule.override];}
        }
        Object.assign(item,rule,{path:rel,key:agent.configKey,format:agent.format,shape});
    } catch(e) {
        // A failing executable or a regression in a previously verified writer is an error.
        // New unsupported shapes stay available for manual setup without an approval request.
        if (e.status != null || (e.code && e.code !== 'ERR_ASSERTION') || previous[id]?.path) throw e;
        item.review=String(e.message).split('\n')[0].slice(0,200);
    }
}
writeFileSync('probe-'+os+'.json',JSON.stringify({version:require('add-mcp/package.json').version,os,clients},null,2)+'\n');
rmSync(home,{recursive:true,force:true});
