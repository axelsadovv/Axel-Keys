"""Exercise the original Screen client in memory; never open a display or actual preferences."""
import json
import math
from pathlib import Path
import struct
import sys
from tempfile import TemporaryDirectory

sys.dont_write_bytecode = True
ROOT = Path(__file__).resolve().parent
sys.path.insert(0,str(ROOT))
import screen
def frame(s, *args, **kwargs):
    data, atlas, t, light, x, y, eco = s.frame(*args, **kwargs)
    assert 0 < len(data) <= 30000*96 and len(data) % 96 == 0
    assert all(math.isfinite(n) and abs(n) < 1e10 for n in memoryview(data).cast('f'))
    if atlas is not None:
        assert len(atlas) == 1024**2 and max(atlas) == 255
    return len(data)//96


def click(s, x, y):
    frame(s, x, y, 1)
    return frame(s, x, y, 0)


def run(folder):
    path = folder / 'desktop.json'
    s = screen.Screen(None, True)
    try:
        s.counters(20555, (5, 1, 2, 12))
        counts = [frame(s)]
        assert s.state[0][2:6] == b'AK18'
        for i in range(1, 8):
            counts.append(click(s, 100, 161+i*44))
            frame(s, 680, 500, 0, -3)
        # The training text is random: two pages may by chance have as many shapes.
        assert len(set(counts)) >= 7, counts
        print('pages (home, training, correction, keys, sounds, programs, interface, general):', counts)
        assert s.drill['scale'] == 1
        frame(s, key=-1002)
        assert s.state[0][412] == 1
        frame(s, key=-1002)
        assert s.state[0][412] == 0
        frame(s, key=6)
        pasted = []
        s.paste = lambda: pasted.append(1) or 'звук'
        frame(s, key=22)
        assert pasted
        frame(s, key=-40)
        frame(s, key=13)
        raw = bytearray(s.state[0])
        raw[407] = 1  # no transitions during coordinate-based tests
    finally:
        s.close()
    assert s.p.returncode == 0
    lists = dict(own=['Линукс'], banned=['слово*'], short=[['спс', 'спасибо']], tab_only=['спс'])
    (folder/'drill.json').write_text(json.dumps(dict(scale=1, rain=123, runs=[], days={})))
    for mode in range(9):
        raw[185] = mode
        raw[184] = 1 + mode%2
        screen.save(path, raw, lists)
        s = screen.Screen(path, True)
        try:
            frame(s)
            assert s.state == (bytes(raw), lists)
            n = click(s, 100, 205)
            frame(s)
            assert s.state[0][185] == mode
            if mode == 8:
                pasted = []
                s.paste = lambda: pasted.append(1) or 'мама мыла раму'
                click(s, 351, 270)
                assert pasted
                frame(s)
                for c in 'мама мыла раму\r':
                    frame(s, key=ord(c))
                assert s.drill['days'] and s.drill['rain'] == 123
            else:
                if mode == 5:
                    frame(s, key=13)
                for c in 'те\x08ст ':
                    frame(s, key=ord(c))
                if mode == 7:
                    frame(s, key=13)
                    assert s.drill['days'] and s.drill['rain'] == 123
            frame(s, key=27)
            print('trainer mode', mode, 'quads', n)
        finally:
            s.close()
        assert s.p.returncode == 0
    print('IPC OK')
    # Files of earlier versions and a damaged look must load: the economy mode, on from the start up
    # to 1.9.1, is switched off once, and only there.
    raw[185], raw[407] = 0, 1
    old = dict(scalars=bytes(raw).hex(), lists=lists)
    for config, eco in [(old, 0), (dict(old, version=3), 0), (dict(old, version=4), 1),
                        (dict(old, version=4, look=7), 1),
                        (dict(old, version=4, look=dict(skin=dict(bend='x', edge=1e300), views={'a': 1})), 1)]:
        path.write_text(json.dumps(config))
        s = screen.Screen(path, True)
        try:
            frame(s)
            assert s.state[1] == lists and s.state[0][407] == eco
            assert s.look['skin']['edge'] <= 60 and s.look['views'] == []
        finally:
            s.close()
        assert s.p.returncode == 0
    print('old and damaged settings OK')
    raw[407]=0
    screen.save(path,raw,lists)
    s=screen.Screen(path,True)
    try:
        import time
        s.notify(-1005,0,0,0,123)
        s.notify(-1004,0,0,1)
        for _ in range(30):
            frame(s,420,333);time.sleep(.025)
        click(s,420,333)
        assert s.practice
        for char in 'при':frame(s,key=ord(char))
        assert s.predictions>0 and not any(s.state[0][84:87])
        print('live keyboard OK')
    finally:s.close()
    shell(folder)


def settle(s, x=0, y=0, frames=80):
    import time
    for _ in range(frames):
        frame(s, x, y)
        if s.wake is None or s.only:
            return True
        time.sleep(.03)
    return False


def shell(folder):
    """What desktop.py and the window say to each other since 1.9.3."""
    path = folder / 'shell.json'
    s = screen.Screen(None, True)
    try:
        frame(s)
        raw = bytearray(s.state[0])
    finally:
        s.close()
    # The person's own training text survives a restart.
    raw[407] = 0
    lists = dict(own=[], banned=[], short=[], tab_only=[])
    screen.save(path, raw, lists, None, 'мама мыла раму\nand a second line')
    s = screen.Screen(path, True)
    try:
        frame(s)
        assert s.custom == 'мама мыла раму\nand a second line', s.custom
        # The input button of the side panel: the window asks, the shell decides.
        s.host(dict(state='off', text='Выключено', note='Сообщение', note_seq=1))
        click(s, 100, 591)
        assert s.action == 30, s.action
        s.host(dict(state='no', text='Нельзя'))
        click(s, 100, 591)
        assert s.action == 0, s.action
        # A screen at 150 %: the picture has its pixels, the window keeps its points.
        s.notify(-1011, 1500)
        for _ in range(3):
            frame(s)
        assert s.size == (1620, 1110) and len(set(s.picture[:1620*1110*4:4099])) > 20, s.size
        s.notify(-1011, 1000)
        frame(s)
        assert s.size == (1080, 740), s.size
        # A resting window with a moving silk asks only for the background.
        assert settle(s, -1000, -1000, 400) and s.only and 50 <= s.wake <= 200, (s.only, s.wake)
        for _ in range(3):
            s.tick()
            assert s.painted in (1, 2, 3, 4) and s.only, (s.painted, s.only)
        # A hand over what can be pressed, and none once the pointer has left.
        for _ in range(3):
            frame(s, 100, 591)
        assert s.hand
        frame(s, -1000, -1000)
        assert not s.hand
    finally:
        s.close()
    assert json.loads(path.read_text())['custom'] == 'мама мыла раму\nand a second line'
    # Nothing moves in economy mode: nothing is asked for.
    raw[407] = 1
    screen.save(path, raw, lists)
    s = screen.Screen(path, True)
    try:
        assert settle(s, -1000, -1000, 400) and s.wake is None, s.wake
    finally:
        s.close()
    print('input button, scale, pacing, own text OK')
    own_sound(folder, raw)
    decisions(folder)


def own_sound(folder, raw):
    import sounds
    import wave
    wav = folder / 'own.wav'
    with wave.open(str(wav), 'wb') as f:
        f.setnchannels(1); f.setsampwidth(2); f.setframerate(44100)
        f.writeframes(b''.join(struct.pack('<h', int(12000*math.sin(i/7))) for i in range(4410)))
    audio = sounds.Sounds(silent=True)
    played = []
    audio._queue = lambda voice: played.append(len(voice.pcm))
    audio.raw = bytearray(raw)
    audio.raw[409] = 1
    struct.pack_into('<4f', audio.raw, 364, 1., 1., 1., 0.)
    usual = len(audio.samples[0])//2
    audio.custom(str(wav))
    # Own sound only while it is the chosen set; choosing a ready one is heard at once.
    for chosen, length in ((0, usual), (10, None)):
        audio.raw[425] = chosen
        audio.play()
        assert (played[-1] == length) if length else (played[-1] != usual), (chosen, played)
    audio.custom(None)
    audio.play()
    assert played[-1] == usual
    print('own key sound OK')


def decisions(folder):
    """Choices desktop.py makes without any display: closing, reconnecting, language, help texts."""
    from types import SimpleNamespace
    import desktop
    Window = desktop.AxelWindow
    memory = folder / 'input.on'

    def window(**more):
        done = []
        w = SimpleNamespace(dead=False, local_only=False, session=None, busy=False, held_off=False, fails=0,
                            reason=None, retry_at=0, lost=0, last_retry=0, memory=memory, pasting=False,
                            modified=set(), done=done, rules=SimpleNamespace(reconnect=True),
                            channel=SimpleNamespace(proc=SimpleNamespace(poll=lambda: None), ready=True, options={}))
        for name in ('hide', 'quit', 'connect_input', 'disconnect_input', 'host_status', 'label',
                     'stop_composer', 'configure_composer'):
            setattr(w, name, lambda name=name: done.append(name))
        w.area = SimpleNamespace(grab_focus=lambda: None)
        w.wanted = lambda: Window.wanted(w)
        w.__dict__.update(more)
        return w
    # The cross hides the window while input is on, and quits otherwise.
    memory.unlink(missing_ok=True)
    w = window(); Window.close(w); assert w.done == ['quit']
    w = window(session=object()); Window.close(w); assert w.done == ['hide']
    memory.touch()
    w = window(); Window.close(w); assert w.done == ['hide']
    w = window(local_only=True); Window.close(w); assert w.done == ['quit']
    # Another input method: step aside for now, but remember that input was on.
    session = SimpleNamespace(name=lambda: 'mozc', previous='xkb:us::eng')
    w = window(session=session); Window.check(w)
    assert 'disconnect_input' in w.done and w.held_off and memory.exists()
    # A layout changed by the desktop, seen before its signal, is no other input method.
    w = window(session=SimpleNamespace(name=lambda: 'xkb:ru::rus', previous='xkb:us::eng')); Window.check(w)
    assert not w.held_off and 'disconnect_input' not in w.done and w.lost == 1
    w = window(session=session); Window.check(w)
    # Having stepped aside, a closed window quits: nothing would be left to stay for.
    w.done.clear(); w.session = None; Window.close(w); assert w.done == ['quit']
    # No engine at all is IBus restarting, with reconnecting switched off too.
    w = window(session=SimpleNamespace(name=lambda: '', previous='xkb:us::eng'),
               rules=SimpleNamespace(reconnect=False))
    Window.check(w); assert not w.held_off and 'disconnect_input' not in w.done and w.lost == 1
    # IBus gone for long: disconnect, keep the wish, try again later.
    session = SimpleNamespace(name=lambda: '', previous='xkb:us::eng')
    w = window(session=session, lost=39); Window.check(w)
    assert 'disconnect_input' in w.done and not w.held_off and memory.exists()
    # No connection at start: tried again from check() while input.on exists, not before its time.
    w = window(); Window.check(w); assert 'connect_input' in w.done
    w = window(retry_at=float('inf')); Window.check(w); assert 'connect_input' not in w.done
    w = window(held_off=True); Window.check(w); assert 'connect_input' not in w.done
    # Only the person forgets it.
    w = window(session=object()); Window.user_toggle(w)
    assert w.done == ['disconnect_input'] and not memory.exists()
    w = window(); Window.user_toggle(w); assert w.done == ['connect_input']
    w = window(); Window.check(w); assert 'connect_input' not in w.done
    print('closing and reconnecting OK')
    assert desktop.language(1) == 'ru' and desktop.language(2) == 'en'
    assert desktop.language(0, dict(LANG='en_GB.UTF-8')) == 'en' and desktop.language(0, {}) == 'ru'
    assert desktop.language(2, dict(LANG='ru_RU.UTF-8')) == 'en'
    good = dict(QT_IM_MODULE='ibus', XMODIFIERS='@im=ibus')
    assert desktop.input_hint(good, False) is None
    for bad in ({}, dict(good, QT_IM_MODULE='fcitx'), dict(good, XMODIFIERS='')):
        assert 'XMODIFIERS=@im=ibus' in desktop.input_hint(bad, False)[1], bad
    kde = dict(XDG_CURRENT_DESKTOP='KDE')
    assert desktop.input_hint(dict(XDG_CURRENT_DESKTOP='GNOME'), True) is None
    assert 'IBus Wayland' in desktop.input_hint(kde, True)[0]
    assert desktop.input_hint(kde, True, '[Wayland]\nInputMethod[$e]=/usr/share/applications/org.freedesktop.IBus.Panel.Wayland.Gtk3.desktop') is None
    # A sandbox that cannot start is explained with the command that helps.
    nowhere = folder / 'none'
    assert 'apt install bubblewrap' in desktop.diagnose(which=lambda _: None, own=nowhere)[0]
    fails = lambda *a, **k: SimpleNamespace(returncode=1, stderr=b'bwrap: No permissions')
    works = lambda *a, **k: SimpleNamespace(returncode=0, stderr=b'')
    assert desktop.diagnose(works, lambda _: '/usr/bin/bwrap', nowhere, nowhere) is None
    (nowhere/'kernel').mkdir(parents=True)
    assert 'No permissions' in desktop.diagnose(fails, lambda _: '/usr/bin/bwrap', nowhere, nowhere/'x')[1]
    (nowhere/'kernel/apparmor_restrict_unprivileged_userns').write_text('1\n')
    assert '.deb' in desktop.diagnose(fails, lambda _: '/usr/bin/bwrap', nowhere, nowhere/'x')[1]
    print('language and help texts OK')


if __name__ == '__main__':
    with TemporaryDirectory() as folder:
        run(Path(folder))
