#!/usr/bin/python3
"""Updates from beginning to end on this computer: a key of its own, a local server, no real address.
Usage: python3 -B test_updates.py AxelKeys-linux-amd64.tar.gz (made by package.sh)"""
import hashlib, http.server, io, os, secrets, subprocess, sys, tarfile, tempfile, threading
from pathlib import Path
tmp = Path(tempfile.mkdtemp(prefix='axel-up-'))
os.environ['XDG_DATA_HOME'], os.environ['XDG_STATE_HOME'] = f'{tmp}/data', f'{tmp}/state'
(tmp / 'state/axel-keys').mkdir(parents=True)
sys.path.insert(0, str(Path(__file__).resolve().parent))
import launch, updates as u

secret = secrets.randbelow(u.N - 1) + 1
q = u._times(secret, u.G)
u.KEY = (q[0].to_bytes(32, 'big') + q[1].to_bytes(32, 'big')).hex()


def sign(text):
    k = secrets.randbelow(u.N - 1) + 1
    r = u._times(k, u.G)[0] % u.N
    s = pow(k, -1, u.N) * (int.from_bytes(hashlib.sha256(text).digest(), 'big') + r * secret) % u.N
    return (r.to_bytes(32, 'big') + s.to_bytes(32, 'big')).hex()


files = {}


class Server(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = files.get(self.path)
        self.send_response(200 if body else 404)
        self.end_headers()
        self.wfile.write(body or b'')

    def log_message(self, *args):
        pass


server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Server)
threading.Thread(target=server.serve_forever, daemon=True).start()
base = f'http://127.0.0.1:{server.server_port}'
real, u.allowed = u.allowed, lambda url: None
u.FEED, u.URL, u.VERSION = base + '/note', base + '/{}', '1.9.0'
launch.VERSION = '1.9.0'
whole = Path(sys.argv[1]).read_bytes()


def archive(version, extra=None, drop=()):
    """The real archive under another number."""
    out = io.BytesIO()
    with tarfile.open(fileobj=io.BytesIO(whole)) as a, tarfile.open(fileobj=out, mode='w:gz', compresslevel=1) as b:
        for m in a:
            if m.name in drop:
                continue
            data = a.extractfile(m).read() if m.isfile() else None
            if m.name == 'AxelKeys/VERSION':
                data = version.encode() + b'\n'
                m.size = len(data)
            b.addfile(m, io.BytesIO(data) if data is not None else None)
        if extra:
            b.addfile(extra, io.BytesIO(b'x' * extra.size))
    return out.getvalue()


def offer(version, data, told=None, signature=None):
    files['/' + version] = data
    text = f'{version}\n{u.URL.format(version)}\n{len(data)}\n{told or hashlib.sha256(data).hexdigest()}\n'.encode()
    files['/note'] = text + (signature or sign(text)).encode() + b'\n'


def refused(why):
    try:
        got = u.update()
    except (ValueError, OSError, subprocess.SubprocessError, tarfile.TarError):
        got = ''
    assert got == '' and u.read(u.HOME / 'current') != '1.9.9', why
    assert not list(u.HOME.glob('new-*')), why
    print('refused:', why)


def packages():
    """What package.sh declares, and its AppArmor steps run in a folder of their own."""
    script = Path(__file__).with_name('package.sh').read_text('utf-8')
    line = lambda start: [x for x in script.splitlines() if x.startswith(start)]
    deb, rpm = line('Depends: ')[0], line('Requires: ')[0]
    for name in ('ibus-gtk3', 'ibus-gtk4'):
        assert name in deb and name in rpm, name
    assert all(x in line('Recommends: ')[1] for x in ('gstreamer1-plugins-base', 'gstreamer1-plugins-good'))
    assert line('depend = gst-plugins-base') and line('depend = gst-plugins-good')
    assert 'conffiles' not in script and '$root/deb/etc' not in script
    with tarfile.open(fileobj=io.BytesIO(whole)) as a:
        assert a.getmember('AxelKeys/launch.py').mode & 0o111
    fake = tmp / 'root'
    for d in ('etc/apparmor.d/abi', 'opt/axel-keys', 'usr/bin'):
        (fake / d).mkdir(parents=True)
    (fake / 'usr/bin/bwrap').write_bytes(b'bwrap')

    def step(name, arg):
        body = script.split(f'cat > "$root/deb/DEBIAN/{name}" <<\'EOF\'\n')[1].split('\nEOF\n')[0]
        for path in ('/etc/apparmor.d', '/usr/bin/bwrap', '/sys/kernel/security/apparmor'):
            body = body.replace(path, str(fake) + path)
        body = body.replace(' /opt/axel-keys/bwrap\n', f' {fake}/opt/axel-keys/bwrap\n')
        subprocess.run(['sh', '-s', arg], input=body.encode(), check=True)

    profile = fake / 'etc/apparmor.d/axel-keys'
    profile.write_text('left by 1.9.2')
    step('postinst', 'configure')
    assert not profile.exists(), 'AppArmor 3 gets no profile'
    (fake / 'etc/apparmor.d/abi/4.0').write_text('')
    step('postinst', 'configure')
    assert 'userns,' in profile.read_text() and (fake / 'opt/axel-keys/bwrap').read_bytes() == b'bwrap'
    step('prerm', 'upgrade')
    assert profile.exists()
    step('prerm', 'remove')
    assert not profile.exists() and not (fake / 'opt/axel-keys/bwrap').exists()
    print('packages: dependencies and the AppArmor profile')


packages()
good = archive('1.9.1')
bad = archive('1.9.9')
offer('1.9.9', bad, signature='11' * 64); refused('a wrong signature')
offer('1.9.9', bad, told='0' * 64); refused('another file than the note names')
offer('1.9.9', good); refused('another version inside')
offer('1.9.9', archive('1.9.9', drop=('AxelKeys/axel-linux',))); refused('a version that does not work')
up = tarfile.TarInfo('AxelKeys/../../up'); up.size = 1
offer('1.9.9', archive('1.9.9', up)); refused('a path out of the folder')
link = tarfile.TarInfo('AxelKeys/link'); link.type = tarfile.SYMTYPE; link.linkname = '/etc/passwd'
offer('1.9.9', archive('1.9.9', link)); refused('a link')
offer('1.8.0', archive('1.8.0')); refused('an older version')
for url in ('http://github.com/x', 'https://github.com.evil.org/x', 'https://evil.org/https://github.com/'):
    try:
        real(url)
        raise SystemExit('allowed ' + url)
    except ValueError:
        pass
assert launch.pick() == u.BASE

offer('1.9.1', good)
assert u.update() == '1.9.1' and u.update() == '1.9.1'
new = u.folder('1.9.1')
assert (new / 'desktop.py').is_file() and os.access(new / 'axel-linux', os.X_OK)
print('installed:', u.read(u.HOME / 'current'))
assert launch.pick() == new and u.read(u.HOME / 'trying') == '1.9.1'
u.VERSION = '1.9.1'; u.started(); u.VERSION = '1.9.0'
assert launch.pick() == new and not (u.HOME / 'trying').exists() and u.read(u.HOME / 'works') == '1.9.1'
print('started and trusted')
offer('1.9.2', archive('1.9.2'))
assert u.update() == '1.9.2' and launch.pick() == u.folder('1.9.2') and new.exists()
# It never said that it works: the next start goes back to the last update that did, not to the
# installed version, and the bad one is not taken again.
assert launch.pick() == new and u.read(u.HOME / 'bad') == '1.9.2' and u.update() == ''
assert launch.pick() == new and new.exists()
print('went back from a version that did not start')
# The next good one is taken as usual, and the folders nobody needs are gone.
offer('1.9.3', archive('1.9.3'))
assert u.update() == '1.9.3' and launch.pick() == u.folder('1.9.3') and new.exists()
u.VERSION = '1.9.3'; u.started()
offer('1.9.4', archive('1.9.4'))
assert u.update() == '1.9.4' and not new.exists() and not u.folder('1.9.2').exists() and u.folder('1.9.3').exists()
u.VERSION = '1.9.0'
# The installed package is newer than everything downloaded: the package wins.
launch.VERSION = '1.9.6'
assert launch.pick() == u.BASE
launch.VERSION = '1.9.0'
# The data folder behind a link: the version that runs is not removed with the old ones.
(tmp / 'link').symlink_to(u.HOME, target_is_directory=True)
real_home, real_base, u.HOME, u.BASE = u.HOME, u.BASE, tmp / 'link', u.folder('1.9.4').resolve()
offer('1.9.6', archive('1.9.6'))
assert u.update() == '1.9.6' and u.BASE.is_dir() and u.folder('1.9.3').is_dir()
u.HOME, u.BASE = real_home, real_base
print('old versions removed, the needed ones kept')
print('Updates OK')
subprocess.run(['rm', '-r', '--', str(tmp)])
