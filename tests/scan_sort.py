# End-to-end test of the Scan and Sort actions on a throwaway library inside the scratch folder.
import json, os, sys, shutil, time, subprocess, urllib.request, urllib.error, urllib.parse
# Usage: scan_sort.py <scratch folder> <facetidy exe> <ui.html> <engine exe> <models folder> <your sample photos>
# <your sample photos> is a folder you supply: two or more sub-folders with photos of faces (JPEG) and, if you like,
# a small MP4 or two. They are only read and copied into the scratch folder; the test never changes them.
if len(sys.argv) < 7: sys.exit(__doc__ or 'usage: scan_sort.py <scratch> <exe> <ui.html> <engine> <models> <sample photos>')
sc, exe, ui, engine, models, src = [os.path.normpath(a) for a in sys.argv[1:7]]
stamp = time.strftime('%H%M%S')
root = os.path.join(sc, 'e2e-' + stamp); lib = os.path.join(root, 'lib'); data = os.path.join(root, 'data'); app = os.path.join(root, 'app')
os.makedirs(lib); os.makedirs(app)
inside = lambda p: os.path.normcase(os.path.normpath(p)).startswith(os.path.normcase(root) + os.sep)
# the engine with its models next to it, as in the installed app
shutil.copy2(engine, os.path.join(app, 'facetidy-engine.exe')); shutil.copytree(models, os.path.join(app, 'models'))
# copies of a few of your sample photos and one or two small videos (the originals are only read)
picked = 0
folders = sorted((d for d in os.listdir(src) if os.path.isdir(os.path.join(src, d)) and not d.startswith('_')),
                 key=lambda d: -len(os.listdir(os.path.join(src, d))))[:2]
for k, d in enumerate(folders):
    out = os.path.join(lib, 'phone', 'album%d' % (k + 1)); os.makedirs(out)
    n = 0
    for f in sorted(os.listdir(os.path.join(src, d))):
        p = os.path.join(src, d, f)
        if f.lower().endswith(('.jpg', '.jpeg')) and os.path.getsize(p) < 6_000_000:
            shutil.copy2(p, os.path.join(out, 'p%02d.jpg' % n)); n += 1; picked += 1
            if n == 15: break
vid = 0
for d in folders:
    for f in sorted(os.listdir(os.path.join(src, d))):
        p = os.path.join(src, d, f)
        if f.lower().endswith('.mp4') and 300_000 < os.path.getsize(p) < 25_000_000 and vid < 2:
            os.makedirs(os.path.join(lib, 'clips'), exist_ok=True); shutil.copy2(p, os.path.join(lib, 'clips', 'v%d.mp4' % vid)); vid += 1
os.makedirs(os.path.join(lib, 'empty-one'))
open(os.path.join(lib, 'phone', 'notes.txt'), 'w').write('not a photo')
print('library:', picked, 'photos,', vid, 'videos in', root)
port = 8797; base = f'http://127.0.0.1:{port}'
srv = subprocess.Popen([exe, 'serve', '--data', data, '--port', str(port), '--ui', ui, '--engine', os.path.join(app, 'facetidy-engine.exe')],
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
time.sleep(1.5)
gen = 0; fails = []
def get(path):
    try:
        r = urllib.request.urlopen(base + path, timeout=30); return r.status, json.loads(r.read())
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b'{}')
def post(path, body, origin=None, g=None):
    body = dict(body); body['gen'] = gen if g is None else g
    req = urllib.request.Request(base + path, data=json.dumps(body).encode(), headers={'Content-Type': 'application/json', 'Origin': origin or base})
    try:
        r = urllib.request.urlopen(req, timeout=120); return r.status, json.loads(r.read())
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b'{}')
def check(name, ok, detail=''):
    print(('PASS ' if ok else 'FAIL ') + name + (('  -> ' + str(detail)) if not ok else ''))
    if not ok: fails.append(name)
def wait_scan(limit=300):
    t0 = time.time(); seen = []
    while time.time() - t0 < limit:
        st = get('/api/scan')[1]; pr = get('/api/progress')[1]
        if pr and pr not in seen[-1:]: seen.append(pr)
        if not st['running']: return st, seen
        time.sleep(0.5)
    return st, seen
q = urllib.parse.quote
try:
    st, s = get('/api/summary'); check('starts with an empty library', st == 200 and s['photos'] == 0, s); gen = s['gen']
    st, pl = get('/api/places'); check('places lists drives', st == 200 and any(p['kind'] == 'drive' and p['path'].upper() == 'C:\\' for p in pl['places']), pl)
    check('places lists home folders', any(p['kind'] == 'home' for p in pl['places']), pl)
    check('ffmpeg found', pl['ffmpeg'] is True, pl)
    st, fl = get('/api/folders?path=' + q(lib)); names = [f['name'] for f in fl['folders']]
    check('folder picker lists subfolders', names == ['clips', 'empty-one', 'phone'] and fl['parent'].lower() == root.lower(), fl)
    st, fl = get('/api/folders?path=' + q(lib + '\\..\\..')); check('folder picker refuses ..', fl['problem'] != '' and fl['folders'] == [], fl)
    st, fl = get('/api/folders?path=' + q('C:\\')); check('drive root lists, no parent', st == 200 and fl['parent'] == '' and len(fl['folders']) > 2, fl)
    st, r = post('/api/scan/start', {'roots': [os.path.join(lib, 'nope')]}); check('scan refuses a missing folder', st == 400, r)
    st, r = post('/api/scan/start', {'roots': []}); check('scan refuses no folder', st == 400, r)
    st, r = post('/api/scan/start', {'roots': [lib], 'photos': False, 'videos': False}); check('scan refuses nothing to look for', st == 400, r)
    st, r = post('/api/scan/start', {'roots': [lib]}, origin='http://evil.example'); check('scan refuses another site', st == 403, r)
    # photos only, one album
    st, r = post('/api/scan/start', {'roots': [os.path.join(lib, 'phone', 'album1')], 'videos': False}); check('scan starts', st == 200 and r['running'], r)
    st2, r2 = post('/api/scan/start', {'roots': [lib]}); check('second scan refused while one runs', st2 == 400, r2)
    st3, r3 = post('/api/sort/preview', {'root': os.path.join(root, 'sorted')}); 
    st4, r4 = post('/api/regroup', {}); check('regroup refused while scanning', st4 == 400 or not get('/api/scan')[1]['running'], r4)
    done, seen = wait_scan(); check('scan 1 finished cleanly', done['ok'] and not done['running'] and done['ended'] != '', done)
    check('scan 1 progress was reported', any(p.get('kind') == 'photo' for p in seen) and seen[-1].get('stage') == 'finished', seen[-3:])
    check('scan 1 found 15 new files', done['new_files'] == 15 and done['new_faces'] > 0, done)
    s = get('/api/summary')[1]; gen = s['gen']; check('page shows them without restart', s['photos'] == 15 and s['faces'] == done['new_faces'] and s['people'] >= 1, s)
    # everything: photos + videos, whole library (album1 is skipped as already scanned)
    st, r = post('/api/scan/start', {'roots': [lib]}); check('scan 2 starts', st == 200 and r['running'], r)
    done, seen = wait_scan(); check('scan 2 finished cleanly', done['ok'], done)
    check('scan 2 did photos then videos', [p.get('kind') for p in seen if p.get('kind') in ('photo', 'video')][:1] == ['photo'] and any(p.get('kind') == 'video' for p in seen), [ (p.get('kind'), p.get('stage')) for p in seen])
    s = get('/api/summary')[1]; gen = s['gen']
    check('library now has all files', s['photos'] == picked + vid and s['videos'] == vid, s)
    names_backups = [f for f in os.listdir(data) if f.startswith('people.backup-')]
    check('names were backed up before regrouping', len(names_backups) >= 1, os.listdir(data))
    check('no lock or stop file left', not os.path.exists(os.path.join(data, 'scan.lock')) and not os.path.exists(os.path.join(data, 'scan.stop')), os.listdir(data))
    # scanning again finds nothing new and changes nothing
    st, r = post('/api/scan/start', {'roots': [lib]}); done, seen = wait_scan()
    check('rescan finds nothing new', done['ok'] and done['new_files'] == 0 and get('/api/summary')[1]['gen'] == gen, done)
    # stop
    big = os.path.join(lib, 'more'); os.makedirs(big)
    one = os.path.join(lib, 'phone', 'album1', 'p00.jpg')
    for i in range(400): shutil.copy2(one, os.path.join(big, 'x%03d.jpg' % i))
    st, r = post('/api/scan/start', {'roots': [big], 'videos': False}); time.sleep(2.5)
    st, r = post('/api/scan/stop', {}); check('stop accepted', st == 200 and r['stopping'], r)
    done, seen = wait_scan(120)
    s2 = get('/api/summary')[1]
    check('scan stopped early and kept what it had', done['ok'] and 0 < done['new_files'] < 400 and seen[-1].get('stage') == 'stopped', (done, seen[-1]))
    shutil.rmtree(big)   # scratch only: these 400 copies are gone again; their index lines point to missing files
    gen = s2['gen']
    # name the biggest groups, then sort
    ppl = sorted(get('/api/people')[1]['people'], key=lambda p: -p['count'])
    check('groups were formed', len(ppl) >= 1 and ppl[0]['count'] >= 5, ppl[:3])
    post('/api/rename', {'id': ppl[0]['id'], 'name': 'Test One'})
    if len(ppl) > 1: post('/api/rename', {'id': ppl[1]['id'], 'name': 'Test Two'})
    sorted_root = os.path.join(root, 'sorted'); assert inside(sorted_root) and inside(data)
    for l in open(os.path.join(data, 'faces.jsonl'), encoding='utf-8'):
        assert inside(json.loads(l)['p']), 'a path outside the scratch folder'
    st, last = get('/api/sort/last'); check('sort box opens: nothing sorted yet', st == 200 and last['list'] == '' and last['named'] >= 1 and len(last['roots']) >= 1, last)
    st, pv = post('/api/sort/preview', {'root': sorted_root}); check('sort preview counts', st == 200 and pv['to_move'] > 0 and pv['moved'] == 0 and len(pv['rows']) == pv['folders'], pv)
    check('preview moved nothing', not os.path.exists(sorted_root))
    st, r = post('/api/sort/preview', {'root': 'People'}); check('sort refuses a folder without a drive', st == 400, r)
    st, r = post('/api/sort', {'root': sorted_root, 'expect': pv['to_move'] + 1}); check('sort refuses a wrong count', st == 400, r)
    st, r = post('/api/sort', {'root': sorted_root, 'expect': pv['to_move']}, g=1); check('sort refuses an old page', st == 409, r)
    st, r = post('/api/sort', {'root': sorted_root, 'expect': pv['to_move']}, origin='http://evil.example'); check('sort refuses another site', st == 403, r)
    before = sorted(os.path.relpath(os.path.join(d, f), lib) for d, _, fs in os.walk(lib) for f in fs)
    st, so = post('/api/sort', {'root': sorted_root, 'expect': pv['to_move']})
    check('sort moved every file', st == 200 and so['moved'] == pv['to_move'] and so['failed'] == 0 and so['list'].startswith('moved-'), so)
    gen = so.get('gen', gen)
    moved_files = sum(len(fs) for _, _, fs in os.walk(sorted_root))
    check('files are in person folders', moved_files == so['moved'] and os.path.isdir(os.path.join(sorted_root, 'Test One')), os.listdir(sorted_root) if os.path.exists(sorted_root) else 'no folder')
    check('other files untouched', os.path.exists(os.path.join(lib, 'phone', 'notes.txt')))
    st, pv2 = post('/api/sort/preview', {'root': sorted_root}); check('nothing left to sort', pv2['to_move'] == 0 and pv2['in_place'] == so['moved'], pv2)
    ppl2 = {p['name']: p['count'] for p in get('/api/people')[1]['people'] if p['name']}
    check('names survive the sort', ppl2.get('Test One') == ppl[0]['count'], ppl2)
    fa = get('/api/person?id=%d&limit=1' % ppl[0]['id'])[1]['faces'][0]; info = get('/api/face?id=%d' % fa['id'])[1]
    check('page knows the new place', inside(info['path']) and '\\sorted\\' in info['path'] and os.path.exists(info['path']), info)
    st, last = get('/api/sort/last'); check('last sort is offered', last['list'] == so['list'] and last['files'] == so['moved'] and last['emptied'] == so['emptied'], (last, so['emptied']))
    empties = [d for d, ds, fs in os.walk(lib) if not ds and not fs]
    st, r = post('/api/sort/empty', {'list': 'moved-wrong.tsv'}); check('tidy-up refuses a wrong list', st == 400, r)
    st, rm = post('/api/sort/empty', {'list': so['list']}); 
    left = [d for d, ds, fs in os.walk(lib) if not ds and not fs]
    check('emptied folders removed, others kept', st == 200 and rm['removed'] >= so['emptied'] and os.path.isdir(os.path.join(lib, 'empty-one')) and os.path.exists(os.path.join(lib, 'phone', 'notes.txt')), (rm, left))
    check('removal was written down', any(f.startswith('removed-empty-folders-') for f in os.listdir(data)), os.listdir(data))
    st, r = post('/api/sort/undo', {'list': 'moved-wrong.tsv'}); check('undo refuses a wrong list', st == 400, r)
    st, ub = post('/api/sort/undo', {'list': so['list']}); check('undo put every file back', st == 200 and ub['back'] == so['moved'] and ub['blocked'] == 0, ub)
    gen = ub.get('gen', gen)
    after = sorted(os.path.relpath(os.path.join(d, f), lib) for d, _, fs in os.walk(lib) for f in fs)
    check('library is exactly as before the sort', after == before, set(before) ^ set(after))
    check('sorted folder is gone again', not os.path.exists(sorted_root) or not any(fs for _, _, fs in os.walk(sorted_root)))
    st, last = get('/api/sort/last'); check('no last sort after undo', last['list'] == '', last)
    check('names survive the undo', {p['name']: p['count'] for p in get('/api/people')[1]['people'] if p['name']}.get('Test One') == ppl[0]['count'])
finally:
    srv.kill()
print('\n%d failed' % len(fails) if fails else '\nALL PASSED', fails)
