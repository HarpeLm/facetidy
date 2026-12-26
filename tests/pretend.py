import json, os, sys, random, math, shutil, time, subprocess, urllib.request, urllib.error
sc = sys.argv[1]; exe = sys.argv[2]; ui = sys.argv[3]
root = os.path.join(sc, 'pretend'); shutil.rmtree(root, ignore_errors=True)
lib = os.path.join(root, 'lib'); data = os.path.join(root, 'data'); os.makedirs(data)
random.seed(7)
def unit(v):
    n = math.sqrt(sum(x*x for x in v)); return [x/n for x in v]
dirs = [unit([random.gauss(0,1) for _ in range(128)]) for _ in range(5)]
def emb(k): return unit([d + random.gauss(0, .03) for d in dirs[k]])
# (folder, file, [person direction per face], video?)
plan = [('A','a1.jpg',[0],0),('A','a2.jpg',[0],0),('A','shared.jpg',[0,2],0),('B','b1.jpg',[1],0),('B','b2.jpg',[1],0),
        ('C','c1.jpg',[2],0),('C','lone.jpg',[3],0),('V','v1.mp4',[0],1),('C','c2.jpg',[2],0)]
assign_by_dir = {0:1, 1:2, 2:3, 3:0}
thumbs = b''; lines = []; assign = []
for folder, name, who, video in plan:
    d = os.path.join(lib, folder); os.makedirs(d, exist_ok=True); p = os.path.join(d, name)
    body = (b'\xff\xd8pretend photo ' + name.encode()) * (400 if video else 3)
    open(p, 'wb').write(body)
    faces = []
    for k in who:
        t = b'\xff\xd8thumb-' + name.encode() + bytes([48 + k]) + b'\xff\xd9'
        f = {'b': [10.0 + 50*len(faces), 10.0, 40.0, 40.0], 'sc': 0.9, 'e': emb(k), 't': [len(thumbs), len(t)]}
        if video: f['n'] = 5; f['ts'] = 4.0
        thumbs += t; faces.append(f); assign.append(assign_by_dir[k])
    rec = {'p': p, 'm': int(os.path.getmtime(p)), 's': os.path.getsize(p), 'w': 200, 'h': 100, 'f': faces}
    if video: rec['v'] = {'d': 12.0, 'fr': 6}
    lines.append(json.dumps(rec))
open(os.path.join(data, 'faces.jsonl'), 'w', encoding='utf-8', newline='\n').write('\n'.join(lines) + '\n')
open(os.path.join(data, 'thumbs.bin'), 'wb').write(thumbs)
json.dump({'next_id': 4, 'persons': {'1': {'name': 'Ali', 'hidden': False, 'locked': True}, '2': {'name': '', 'hidden': False, 'locked': False}, '3': {'name': 'Siti', 'hidden': False, 'locked': True}}, 'assign': assign, 'threshold': 0.6, 'rejected': []}, open(os.path.join(data, 'people.json'), 'w'))
# safety: every path in this index must be inside the scratch folder
for l in open(os.path.join(data, 'faces.jsonl'), encoding='utf-8'):
    assert os.path.normcase(json.loads(l)['p']).startswith(os.path.normcase(os.path.normpath(root))), 'path outside scratch'
print('pretend library ready, all', len(lines), 'paths inside scratch')
port = 8798; base = f'http://127.0.0.1:{port}'
srv = subprocess.Popen([exe, 'serve', '--data', data, '--port', str(port), '--ui', ui], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
time.sleep(1.5)
gen = 0; fails = []
def bare(path, body=None, headers=None):
    """A request with exactly the headers given (no Origin added), to prove what the app refuses."""
    req = urllib.request.Request(base + path, data=None if body is None else json.dumps(body).encode(), headers=headers or {})
    try:
        return urllib.request.urlopen(req, timeout=20).status
    except urllib.error.HTTPError as e:
        return e.code
def get(path, headers=None, raw=False):
    try:
        r = urllib.request.urlopen(urllib.request.Request(base + path, headers=headers or {}), timeout=20)
        b = r.read(); return r.status, (b if raw else json.loads(b)), dict(r.headers)
    except urllib.error.HTTPError as e:
        b = e.read(); return e.code, (b if raw else json.loads(b or b'{}')), dict(e.headers)
def post(path, body, origin=None, g=None):
    body = dict(body); body['gen'] = gen if g is None else g
    req = urllib.request.Request(base + path, data=json.dumps(body).encode(), headers={'Content-Type': 'application/json', 'Origin': origin or base})
    try:
        r = urllib.request.urlopen(req, timeout=60); return r.status, json.loads(r.read())
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b'{}')
def check(name, ok, detail=''):
    print(('PASS ' if ok else 'FAIL ') + name + (('  -> ' + str(detail)) if detail != '' and not ok else ''))
    if not ok: fails.append(name)
def people(): return {p['id']: p for p in get('/api/people')[1]['people']}
ex = lambda folder, name: os.path.exists(os.path.join(lib, folder, name))
try:
    s = get('/api/summary')[1]; gen = s['gen']
    check('summary counts', (s['photos'], s['videos'], s['faces'], s['people'], s['named'], s['ungrouped']) == (9, 1, 10, 3, 2, 1), s)
    st, page, _ = get('/', raw=True); check('page served', st == 200 and b'Face Grouper' in page)
    st, t, hd = get('/thumb?id=0', raw=True); check('thumbnail bytes', st == 200 and t.startswith(b'\xff\xd8thumb-a1.jpg'), t[:20])
    st, ph, hd = get('/photo?id=0', raw=True); check('photo bytes', st == 200 and ph.startswith(b'\xff\xd8pretend photo a1.jpg'))
    st, vd, hd = get('/photo?id=7', headers={'Range': 'bytes=10-29'}, raw=True); check('video piece (range)', st == 206 and len(vd) == 20 and hd.get('Content-Range', '').startswith('bytes 10-29/'), (st, len(vd), hd.get('Content-Range')))
    st, vd, hd = get('/photo?id=7', raw=True); check('video without range', st in (200, 206) and len(vd) == os.path.getsize(os.path.join(lib, 'V', 'v1.mp4')), (st, len(vd)))
    fi = get('/api/face?id=8')[1]; check('face info for video', fi['video'] and fi['frames'] == 5 and abs(fi['at'] - 4.0) < .01 and abs(fi['seconds'] - 12) < .01 and fi['playable'], fi)
    # refusals
    st, r = post('/api/rename', {'id': 2, 'name': 'X'}, origin='http://evil.example'); check('other site refused', st == 403, (st, r))
    st, r = post('/api/rename', {'id': 2, 'name': 'X'}, g=1); check('old page refused', st == 409, (st, r))
    check('nothing renamed by refusals', people()[2]['name'] == '')
    # names
    st, r = post('/api/rename', {'id': 2, 'name': 'Abu'}); check('rename', st == 200 and people()[2]['name'] == 'Abu', (st, r))
    st, r = post('/api/move', {'faces': [7], 'name': 'Baru'}); pp = people(); new = [i for i, p in pp.items() if p['name'] == 'Baru']
    check('move face to a new name', st == 200 and len(new) == 1 and pp[new[0]]['count'] == 1, (st, r))
    st, r = post('/api/move', {'faces': [7], 'name': 'siti'}); pp = people(); check('move face to a saved name (any letter case)', st == 200 and pp[3]['count'] == 4 and not any(p['name'] == 'Baru' and p['count'] for p in pp.values()), (st, r, pp))
    st, r = post('/api/move', {'faces': [7], 'to': 0}); check('not this person', st == 200 and people()[3]['count'] == 3 and get('/api/people')[1]['ungrouped'] == 1, (st, r))
    st, r = post('/api/hide', {'id': 2, 'hidden': True}); check('hide', st == 200 and people()[2]['hidden'] is True, (st, r))
    post('/api/hide', {'id': 2, 'hidden': False})
    st, r = post('/api/reject', {'a': 1, 'b': 2}); check('mark as different', st == 200, (st, r))
    sim = get('/api/similar?id=1')[1]['similar']; check('different pair no longer offered', all(o['id'] != 2 for o in sim), sim)
    st, r = post('/api/rename', {'id': 2, 'name': 'Siti'}); pp = people(); check('rename to a saved name joins that person', st == 200 and r.get('id') == 3 and 2 not in pp and pp[3]['count'] == 5, (st, r))
    saved = json.load(open(os.path.join(data, 'people.json'))); check('names file on disk kept in step', saved['persons']['3']['name'] == 'Siti' and '2' not in saved['persons'], saved['persons'])
    # delete: preview, refusals, forever
    st, pv = post('/api/delete/preview', {'persons': [1]}); check('delete preview', st == 200 and (pv['faces'], pv['photos'], pv['shared']) == (4, 4, 1), pv)
    st, r = post('/api/delete', {'persons': [1], 'mode': 'forever', 'include_shared': False, 'expect': 99}); check('delete refused when the count does not match', st >= 400 and ex('A', 'a1.jpg'), (st, r))
    st, r = post('/api/delete', {'persons': [1], 'mode': 'forever', 'include_shared': False, 'expect': 3}, g=1); check('delete refused from an old page', st == 409 and ex('A', 'a1.jpg'), (st, r))
    st, r = post('/api/delete', {'persons': [1], 'mode': 'forever', 'include_shared': False, 'expect': 3}, origin='http://localhost:1'); check('delete refused from another site', st == 403 and ex('A', 'a1.jpg'), (st, r))
    st, r = post('/api/delete', {'persons': [1], 'mode': 'shred', 'include_shared': False, 'expect': 3}); check('delete refused with an unknown mode', st >= 400 and ex('A', 'a1.jpg'), (st, r))
    st, r = post('/api/delete', {'persons': [1], 'mode': 'forever', 'include_shared': False, 'expect': 3})
    check('delete forever', st == 200 and r['deleted'] == 3 and not ex('A', 'a1.jpg') and not ex('A', 'a2.jpg') and not ex('V', 'v1.mp4') and ex('A', 'shared.jpg'), (st, r))
    gen = r.get('gen', gen); s = get('/api/summary')[1]
    check('index shrank with the files', (s['photos'], s['faces'], s['videos']) == (6, 7, 0) and s['gen'] == gen, s)
    check('other files untouched', all(ex(*x) for x in [('B', 'b1.jpg'), ('B', 'b2.jpg'), ('C', 'c1.jpg'), ('C', 'c2.jpg'), ('C', 'lone.jpg')]))
    log = open(os.path.join(data, 'deleted.log'), encoding='utf-8').read(); check('delete log written', log.count('a1.jpg') == 1 and 'v1.mp4' in log, log[:200])
    st, t, _ = get('/thumb?id=0', raw=True); check('thumbnails follow the new face numbers', st == 200 and t.startswith(b'\xff\xd8thumb-shared.jpg'), t[:24])
    # a file that vanished behind the app's back, then the Recycle Bin
    os.remove(os.path.join(lib, 'C', 'c2.jpg'))
    pp = people(); st, pv = post('/api/delete/preview', {'persons': [3]}); n = pv['photos'] - pv['shared']
    st, r = post('/api/delete', {'persons': [3], 'mode': 'bin', 'include_shared': False, 'expect': n})
    check('Recycle Bin delete (one file already gone)', st == 200 and r['deleted'] + r['already_gone'] == n and r['already_gone'] == 1 and not ex('B', 'b1.jpg') and not ex('B', 'b2.jpg') and not ex('C', 'c1.jpg') and ex('A', 'shared.jpg') and ex('C', 'lone.jpg'), (st, r, pv))
    gen = r.get('gen', gen); s = get('/api/summary')[1]; check('index after Recycle Bin delete', (s['photos'], s['faces']) == (2, 3), s)
    st, r = post('/api/regroup', {}); check('regroup runs', st == 200, (st, r))
    check('names survive regroup', any(p['name'] == 'Siti' for p in people().values()))
    st, pr, _ = get('/api/progress', raw=True); check('progress answers', st == 200, pr[:60])
    # only this computer's own page may talk to the app
    check('a change without an Origin is refused', bare('/api/rename', {'person': 1, 'name': 'x', 'gen': 0}, {'Content-Type': 'application/json'}) == 403)
    check('a change from another website is refused', bare('/api/rename', {'person': 1, 'name': 'x', 'gen': 0}, {'Content-Type': 'application/json', 'Origin': 'http://evil.example:%d' % port}) == 403)
    check('a request addressed to another name is refused', bare('/api/people', None, {'Host': 'evil.example:%d' % port}) == 403)
    check('the page itself still answers', bare('/api/people') == 200)
finally:
    srv.kill()
print('\n%d failed' % len(fails) if fails else '\nall passed')
