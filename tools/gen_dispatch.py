#!/usr/bin/env python3
"""Erzeugt src/api/dispatch.rs: Zuordnung PowerShell-Handlername -> Rust-Funktion.
Nur Funktionen, die im Rust-Code existieren, werden eingetragen; fehlende melden 501 (nur während der Portierung)."""
import os, re, sys
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
modmap = {
 'AdHealth':'ad::health','Admins':'ad::admins','Api.AdServers':'api::ad_servers','Api.Admin':'api::admin','Api.Backup':'api::backup',
 'Api.Booking':'api::booking','Api.Browse':'api::browse','Api.Groups':'api::groups','Api.Meta':'api::meta','Api.MetaChanges':'api::meta_changes',
 'Api.Public':'api::public','Api.Staff':'api::staff','Api.Update':'api::update','Damages':'domain::damages','DeviceImport':'domain::device_import','DirBrowse':'ad::dirbrowse',
 'Guest':'auth::guest','ImageSearch':'meta::image_search','Inventory':'domain::inventory','Kinds':'domain::kinds','Labels':'domain::labels',
 'LocalAccounts':'auth::local_accounts','Mail':'mail','MetaCache':'meta::cache','MetaCovers':'meta::covers','MetaManager':'meta::manager','MetaSync':'meta::sync',
 'Permissions':'auth::permissions','Reports':'domain::reports','Rescue':'auth::rescue','Settings':'settings','Setup':'auth::setup','Users':'domain::users',
}
def snake(h):
    n = h.replace('Invoke-Api', 'invoke_api_')
    n = re.sub(r'(?<=[a-z0-9])([A-Z])', r'_\1', n)
    return n.lower().replace('__', '_')
def modfile(mod):
    p = os.path.join(root, 'src', *mod.split('::'))
    for c in (p + '.rs', os.path.join(p, 'mod.rs')):
        if os.path.exists(c): return c
    return None
lines = []
missing = []
for l in open(os.path.join(root, 'tools', 'handlers.txt')):
    h, f = l.split()
    mod = modmap[f]
    fn = snake(h)
    path = modfile(mod)
    if path and re.search(r'pub async fn ' + fn + r'\(', open(path, encoding='utf-8').read()):
        lines.append(f'        "{h}" => crate::{mod}::{fn}(req).await,')
    else:
        missing.append(h)
out = ['//! Erzeugt von tools/gen_dispatch.py – nicht von Hand ändern.', '//! Zuordnung der Handlernamen aus der Routentabelle (Http.ps1) zu den Rust-Funktionen.', '',
       'use crate::error::ApiResult;', 'use crate::http::{Reply, Req};', '',
       'pub async fn dispatch(req: &mut Req) -> ApiResult<Reply> {', '    match req.handler {']
out += lines
out += ['        other => Err(crate::error::ApiError::msg(format!("Handler nicht implementiert: {other}"))),', '    }', '}', '']
open(os.path.join(root, 'src', 'api', 'dispatch.rs'), 'w', encoding='utf-8').write('\n'.join(out))
print(f'{len(lines)} Handler zugeordnet, {len(missing)} fehlen')
if '-v' in sys.argv: print('\n'.join(missing))
