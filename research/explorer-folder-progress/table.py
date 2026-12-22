import json,glob,sys
def load(p):
    b=open(p,'rb').read(); return b.decode('utf-16') if b[:2]==b'\xff\xfe' else b.decode('utf-8-sig')
for h in sorted(glob.glob('*/host.json')):
    d=json.loads(load(h)); print(h.split('/')[0],d['os']['Caption'],d['os']['BuildNumber'],'RTP',d['defender'].get('RealTimeProtectionEnabled'),[ (x['FriendlyName'],x['MediaType']) for x in d['disks']])
for f in sorted(glob.glob('*/*.jsonl')):
    print('==',f.split('/')[0]); agg={}
    for l in load(f).splitlines():
        if not l.strip(): continue
        d=json.loads(l)
        if 'failed' in d: print(d); continue
        k=(d['drive'],d['layout'],d['count'],'demand' if d['demand'] else 'eager',d['batch'],d['threads']); agg.setdefault(k,[]).append(d)
    for k,v in agg.items():
        m=lambda g: ' '.join(str(round(g(d) or 0)) for d in v)
        print(*k,'| 1st batch',m(lambda d:d['first_batch_ms']),'| usable',m(lambda d:d['usable_ms']),'| list',m(lambda d:d['first_list'].get('ms')),'| inner',m(lambda d:(d['inner_list'] or {}).get('ms')),'| walk',m(lambda d:d['walk_ms']),'| rows',v[0]['first_list'].get('rows'),(v[0]['walk'] or {}).get('files'),'| MB',m(lambda d:d['disk_bytes']/1048576),'| ws',m(lambda d:d['peak_working_set']/1048576),'| close',m(lambda d:d['close_ms']),v[0]['close'] or '')
