#!/usr/bin/python3 -I
"""Run with /usr/bin/python3 -I -B check.py [--advanced]; TEST_DIR selects the port."""
import argparse
import os
from pathlib import Path
import resource
import subprocess as sp
import sys
import tempfile
import time

DEFAULT = Path(__file__).resolve().parent
BASE = Path(os.environ.get('TEST_DIR', DEFAULT)).resolve()
SCRIPT = Path(__file__).resolve()


def launch(advanced):
    if not (BASE / 'desktop.py').is_file():
        raise SystemExit(f'Нет desktop.py в {BASE}')
    with tempfile.TemporaryDirectory(prefix='axel-qa-', dir='/tmp') as tmp:
        root = Path(tmp)
        env = dict(PATH='/usr/bin:/bin', LC_ALL='C.UTF-8', HOME=tmp, TMPDIR=tmp,
                   TEST_DIR=str(BASE), GDK_BACKEND='x11', GTK_IM_MODULE='ibus',
                   GSETTINGS_BACKEND='memory', NO_AT_BRIDGE='1',
                   IBUS_ADDRESS=f'unix:path={tmp}/bus',
                   DBUS_SYSTEM_BUS_ADDRESS=f'unix:path={tmp}/no-system-bus')
        for var in ('XDG_CONFIG_HOME', 'XDG_RUNTIME_DIR', 'XDG_DATA_HOME', 'XDG_CACHE_HOME'):
            (root / var).mkdir(mode=0o700)
            env[var] = str(root / var)
        software = sorted(Path('/usr/share/vulkan/icd.d').glob('lvp_icd*.json'))
        if software:
            env['VK_DRIVER_FILES'] = str(software[0])
        # No host service directories or D-Bus activation of desktop services.
        config = root / 'privateSession.conf'
        config.write_text(f'''<busconfig>
          <type>session</type><listen>unix:path={tmp}/session</listen>
          <auth>EXTERNAL</auth>
          <policy context="default">
            <allow own="*"/><allow send_destination="*"/><allow receive_sender="*"/>
          </policy>
        </busconfig>''')
        cmd = ['xvfb-run', '-a', '-s', '-screen 0 1350x900x24 -nolisten tcp',
               'dbus-run-session', f'--config-file={config}', '--',
               'timeout', '-k', '5', '60' if not advanced else '420', '/usr/bin/python3', '-I', '-B', str(SCRIPT),
               '--worker', tmp]
        if advanced:
            cmd.append('--advanced')
        result = sp.run(cmd, cwd=tmp, env=env, capture_output=True, text=True)
        # xvfb-run merges stdout and stderr. Suppress unrelated GTK/Vulkan noise.
        lines = (result.stdout + result.stderr).splitlines()
        report = [s for s in lines if s.startswith(('OK:', 'FAIL:', 'RESULT:'))]
        if not any(s.startswith('RESULT:') for s in report):
            print('\n'.join(lines[-16:]), file=sys.stderr)
            return result.returncode or 1
        print('\n'.join(report))
        return result.returncode


def worker(root, advanced):
    address = f'unix:path={root}/bus'
    if not (root.parent == Path('/tmp') and root.name.startswith('axel-qa-')
            and Path.cwd() == root and os.environ.get('HOME') == str(root)
            and os.environ.get('IBUS_ADDRESS') == address and not (root / 'bus').exists()
            and os.environ.get('DBUS_SESSION_BUS_ADDRESS', '').split(',')[0] == f'unix:path={root}/session'
            and Path(os.environ['XAUTHORITY']).is_relative_to(root)
            and os.environ['DISPLAY'].startswith(':') and sys.flags.isolated and sys.dont_write_bytecode):
        raise RuntimeError('Нет изолированной сессии')
    daemon = sp.Popen(['ibus-daemon', '-s', '-a', address, '--cache=none', '-E', 'disable'])
    try:
        deadline = time.monotonic() + 6
        while not (root / 'bus').is_socket():
            if daemon.poll() is not None or time.monotonic() > deadline:
                raise RuntimeError('Нет локального сокета IBus')
            time.sleep(.03)
        return exercise(root, advanced)
    finally:
        if daemon.poll() is None:
            daemon.terminate()
            try:
                daemon.wait(3)
            except sp.TimeoutExpired:
                daemon.kill()
                daemon.wait()


def exercise(root, advanced):
    sys.path.insert(0, str(BASE))
    import desktop  # imports bridge, which calls IBus.init() once
    import bridge
    from gi.repository import GLib, Gtk, Gdk, GdkX11

    bridge.SETTINGS = root / 'preferences.json'
    if bridge.IBus.get_address().split(',')[0] != os.environ['IBUS_ADDRESS']:
        raise RuntimeError('Чужой адрес IBus')
    bus = desktop.Session()
    if not bus.name():
        bus.bus.set_global_engine('xkb:us::eng')
    orig = bus.name()
    if not orig.startswith('xkb:'):
        raise RuntimeError(f'Нет исходного XKB: {orig!r}')

    failures = []
    passed = 0

    def check(name, got, expected=True):
        nonlocal passed
        if got == expected:
            passed += 1
        else:
            failures.append(f'{name}: {got!r}, ожидалось {expected!r}')

    def exception(kind, value, tb):
        failures.append(f'{kind.__name__}: {value}')

    # The words below are checked without the capital at the start of a sentence.
    configure = bridge.Channel.configure

    def lower(self, raw, lists):
        configure(self, raw, lists)
        self.options['capitals'] = False
    bridge.Channel.configure = lower
    sys.excepthook = exception  # GTK callbacks otherwise only write to stderr
    w = desktop.AxelWindow(root / 'desktop.json', silent=True)
    w.show_all()
    w.area.grab_focus()
    external = Gtk.Window(title='QA Gtk.Entry')
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    external.add(box)
    entry, password = Gtk.Entry(), Gtk.Entry()
    password.set_input_purpose(Gtk.InputPurpose.PASSWORD)
    password.set_visibility(False)
    box.add(entry)
    box.add(password)

    def xdo(*args):
        sp.run(['xdotool', *args], check=True, timeout=3)

    def focus(window, widget):
        window.get_display().sync()
        xdo('windowfocus', str(window.get_window().get_xid()))
        widget.grab_focus()
        yield 250
        check('фокус ' + window.get_title(), widget.has_focus())

    def key(*keys):
        xdo('key', '--delay', '55', *keys)
        yield 240

    def edit(label, source, expected, trigger='space', field=entry):
        field.set_text(source)
        field.set_position(-1)
        yield 130
        yield from key(trigger)
        check(label, field.get_text(), expected)

    def undo(original, label):
        yield from key('Shift_L', 'Shift_L')
        check(label, entry.get_text(), original)

    def toggle(enabled):
        w.toggle.clicked()
        yield 800
        check('IBus после переключения', bus.name(), desktop.NAME if enabled else orig)
        check('состояние окна', bool(w.session), enabled)
        check('кнопка доступна', w.toggle.get_sensitive() and not w.busy)

    def steps():
        yield from focus(w, w.area)
        check('отрисовка', w.get_mapped() and w.surface is not None and hasattr(w, 'left'))
        check('запуск без захвата ввода', bus.name(), orig)
        if advanced:
            w.load_photo(BASE/'axel.png');w.refresh(0,0,0,0,0)
            check('свой фон', w.photo and w.picture_path.is_file())
            check('права изображения',w.picture_path.stat().st_mode&0o777,0o600)
            w.action(4);w.refresh(0,0,0,0,0)
            check('удаление фона',not w.photo and not w.picture_path.exists())
            check('команды не попали в настройки',w.screen.state[0][84],0)
        yield from toggle(True)
        external.show_all()
        yield from focus(external, entry)
        if advanced:
            from Xlib import X
            from Xlib.ext import xtest
            x=desktop.Axel.x11
            def physical(*codes):
                for code in codes:
                    for event in (X.KeyPress,X.KeyRelease):xtest.fake_input(x,event,code)
                    x.sync();yield 45
                yield 220
            sp.run(['setxkbmap','-layout','us,ru,ru','-option','grp:alt_shift_toggle'],check=True)
            yield 200
            yield from physical(42,43,28,40,28,57,65)
            check('ghtdtn → привет',entry.get_text(),'привет ')
            yield from undo('ghtdtn ','отмена со сменой группы')
            yield from physical(38)
            check('EN после отмены',entry.get_text(),'ghtdtn a')
            yield from edit('раскладка с опечаткой','ghdbtn','привет ')
            yield from physical(38)
            check('следующая клавиша RU',entry.get_text(),'привет ф')
            entry.set_text('');yield 130
            yield from physical(43,26,46,32,65,38)
            check('рудщ → hello и следующая клавиша EN',entry.get_text(),'hello a')
            w.rules._save(dict(switch_layout=False))
            yield from edit('исправление без переключения','ghtdtn','привет ')
            yield from physical(38)
            check('не переключать',entry.get_text(),'привет a')
            w.rules._save(dict(switch_layout=True))
            sp.run(['setxkbmap','-layout','us','-option',''],check=True);yield 250
            yield from edit('только одна группа','ghtdtn','привет ')
            import app_rules
            from unittest.mock import patch
            with patch.object(app_rules,'_classes',return_value={'chromium'}) as classes:
                check('Chromium по умолчанию',w.rules.mode(x,helium=True),'on')
                w.rules._save(dict(chromium=False));w.rules.reload()
                check('Chromium выключен',w.rules.mode(x,helium=True),'off')
                w.rules._save(dict(chromium=True));w.rules.reload()
                check('Chromium по выбору',w.rules.mode(x,helium=True),'on')
                for names in ({'vesktop'},{'discord'},{'org.telegram.desktop'},{'unlisted'},{'org.gnome.texteditor'}):
                    classes.return_value=names
                    check('поддержка '+str(names),w.rules.mode(x,helium=True),'on')
                for names in ({'chromium','keepassxc'},{'chromium','kitty'},{'steam_app_123'}, {'minecraft'}, {'cs2'}, {'steam_app_123','discord'}, {'game-win64-shipping.exe'}, {'bitwarden'},{'org.gnome.seahorse.application'},{'org.kde.kwalletmanager5'}, {'proton-pass'}, {'i3lock'}, {'pinentry-gtk-2'}, {'keepassxc','vesktop'}):
                    classes.return_value=names
                    check('защита при композиции '+str(names),w.rules.mode(x,helium=True),'off')
                for names in ({'code'},{'codium','vscodium'},{'jetbrains-idea'},{'dev.zed.zed'},{'sublime_text'},{'cursor'}):
                    classes.return_value=names
                    check('редактор кода '+str(names),w.rules.mode(x,helium=False),'off')
                    check('защита GTK '+str(names),w.rules.mode(x),'off')
                classes.return_value={'vesktop'}
                w.rules._save(dict(deny=['vesktop']))
                check('исключение Vesktop',w.rules.mode(x,helium=True),'off')
                w.rules._save(dict())
            xid=external.get_window().get_xid();win=x.create_resource_object('window',xid)
            from Xlib import Xatom
            steam=x.intern_atom('STEAM_GAME');win.change_property(steam,Xatom.CARDINAL,32,[123]);x.sync()
            yield from edit('окно Steam с неизвестным классом','helo','helo ')
            win.delete_property(steam);x.sync()
        yield from edit('русский', 'превет', 'привет ')
        yield from undo('превет ', 'отмена замены')
        yield from undo('привет ', 'повтор замены')
        yield from edit('английский', 'helo', 'hello ')
        yield from edit('пропуск', 'helo', 'helo ', 'shift+space')
        yield from edit('F8', 'превет', 'привет', '74')  # by its number: xdotool adds Alt to the name
        yield from edit('префикс подсказки', 'he', 'hel', 'l')
        yield from key('Tab')
        check('Tab', entry.get_text(), 'hello ')
        yield from undo('hel', 'отмена Tab')
        yield from focus(external, password)
        yield from edit('пароль', 'превет', 'превет ', field=password)
        yield from focus(external, entry)
        yield from edit('после пароля', 'превет', 'привет ')
        yield from key('ctrl+alt+j')
        check('пауза', w.channel.options['paused'])
        yield from edit('ввод на паузе', 'helo', 'helo ')
        yield from key('ctrl+alt+j')
        check('снятие паузы', w.channel.options['paused'], False)
        yield from edit('после паузы', 'helo', 'hello ')
        # Firefox, Chromium and Qt keep owning PRIMARY after the text is deselected.
        Gtk.Clipboard.get(Gdk.SELECTION_PRIMARY).set_text('left over', -1)
        entry.set_text('превет')
        entry.set_position(-1)
        yield 200
        # One at a time: a letter, BackSpace and space faster than the program can answer are a race
        # in GTK itself, the same in 1.9.2.
        for k in ('a', 'BackSpace', 'space'):
            yield from key(k)
        check('после снятого выделения', entry.get_text(), 'привет ')
        entry.set_text('превет')
        entry.select_region(0, -1)
        yield 200
        yield from key('74')
        check('F8 при выделенном тексте', entry.get_text(), 'превет')
        if advanced:
            for before,after in [('автокорект','автокоррект'),
                                 ('пргрмирвание','программирование'),
                                 ('пажалутса','пожалуйста'),('autocorect','autocorrect')]:
                yield from edit('несколько ошибок: '+before,before,after+' ')
                yield from undo(before+' ','отмена сложной замены: '+before)
            for before, after in [('пр ивет', 'привет'), ('превет!', 'привет!'),
                                  ('я я', 'я'), ('изза', 'из-за'), ('как дила', 'как дела'),
                                  ('думаю что','думаю, что'),('привет саша','привет, Саша'),
                                  ('я ушел потому что','я ушел, потому что'),('во-первых это','во-первых, это'),
                                  ('мне все равно','мне всё равно'),('поlтвердите','подтвердите'),
                                  ('preеends','pretends'),('exetnt','extent'),
                                  ('мне не нравиться','мне не нравится'),
                                  ('бессоница','бессонница'),('щастья','счастья'),
                                  ('pronounciation','pronunciation'),('acomodation','accommodation')]:
                yield from edit(before, before, after + ' ')
                if ' ' in before:
                    yield from undo(before + ' ', 'отмена: ' + before)
            for text in ('https://site.test/helo','user@helo.test','/tmp/helo','my_helo','СПб','театральную ложу',
                         'Vesktop','думаю, что','все пришли','Pабота','user@preеends.test',
                         'ему может не понравиться','он будет учиться','может мне нравиться'):
                yield from edit('защита '+text,text,text+' ')
            for flag,text in [('commas','думаю что'),('yo','мне все равно'),('mixed_layout','поlтвердите')]:
                w.channel.options[flag]=False
                yield from edit('выключено '+flag,text,text+' ')
                w.channel.options[flag]=True
            for setting,expected in enumerate(('слово  ','слово ','слово. ')):
                w.channel.spaces=setting
                yield from edit('двойной пробел '+str(setting),'слово ',expected)
            w.channel.options['confirm']=True
            yield from edit('без подтверждения','helo','helo ')
            yield from edit('ввод для подтверждения','hel','helo','o')
            yield from key('Tab')
            check('подтверждение', entry.get_text(),'hello ')
            w.channel.options['confirm']=False
            w.channel.index_lists(dict(own=['helo'],banned=[],short=[['xyz','long form']],tab_only=['xyz']))
            yield from edit('свой словарь','helo','helo ')
            yield from edit('сокращение только по Tab','xyz','xyz ')
            yield from edit('префикс сокращения','xy','xyz','z')
            yield from key('Tab')
            check('применить сокращение',entry.get_text(),'long form ')
            w.channel.configure(*w.screen.state)
            w.rules._save(dict(feedback=True))
            check('учёт отмен',w.rules.reload() and w.rules.feedback)
            for i in range(2):
                yield from edit('до отмены '+str(i),'helo','hello ')
                yield from undo('helo ','отказ от замены')
                yield from key('a')
            yield from edit('после двух отмен','helo','helo ')
        yield from toggle(False)
        ipc=Path(os.environ['XDG_RUNTIME_DIR'])/'axel-keys-prompt.sock'
        check('отключение плагина', not ipc.exists())
        yield from edit('ввод выключен', 'helo', 'helo ')
        yield from toggle(True)
        yield from edit('повторное включение', 'helo', 'hello ')
        if advanced:
            check('канал OpenCode',ipc.is_socket() and ipc.stat().st_mode & 0o777==0o600)
            w.rules._save(dict(opencode=False));w.configure_composer()
            check('плагин выключен',not ipc.exists())
            w.rules._save(dict());w.configure_composer()
            bus.bus.set_global_engine(orig);yield 3700
            check('IBus после сброса',bus.name(),desktop.NAME)
            yield from edit('после сброса IBus','helo','hello ')
            for _ in range(4):bus.bus.set_global_engine(orig);yield 350
            check('смена раскладки в GNOME',bus.name(),desktop.NAME)
            w.session.on=False;w.last_retry=time.monotonic()  # the slow way back, when the quick one is off
            bus.bus.set_global_engine(orig);yield 220
            for _ in range(4):w.check()
            check('повторный сброс: ожидаем',bus.name()==orig and w.lost>=3 and w.session is not None)
            check('плагин приостановлен',not ipc.exists())
            check('можно отключить во время ожидания',w.toggle.get_sensitive())
            w.last_retry-=31;w.check();yield 800
            check('повторное восстановление',bus.name(),desktop.NAME)
            check('канал снова подключён',ipc.is_socket())
            yield from edit('после второго сброса','helo','hello ')
            bus.bus.set_global_engine(orig);yield 220
            w.check();w.check();yield from toggle(False)
            w.last_retry-=31;w.check();yield 250
            check('явное отключение отменяет повтор',bus.name(),orig)
            yield from toggle(True)

    sequence = steps()
    finished = False

    def advance():
        nonlocal finished
        try:
            GLib.timeout_add(next(sequence), advance)
            return False
        except StopIteration:
            finished = True
        except Exception:
            exception(*sys.exc_info())
        # The cross only hides the window while input is on.
        w.quit()
        return False

    GLib.timeout_add(350, advance)
    Gtk.main()
    check('завершение сценария', finished)
    check('ошибка окна', getattr(w, 'error', None), None)
    check('окно закрыто', w.dead and not w.get_visible())
    check('XKB после закрытия', bus.name(), orig)
    external.destroy()
    for message in failures:
        print('FAIL:', message)
    print(f'RESULT: успешно {passed}, ошибок {len(failures)}; XKB {orig} → {bus.name()}')
    return int(bool(failures))


if __name__ == '__main__':
    os.umask(0o077)
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--advanced', action='store_true')
    parser.add_argument('--worker', type=Path, help=argparse.SUPPRESS)
    args = parser.parse_args()
    raise SystemExit(worker(args.worker, args.advanced) if args.worker else launch(args.advanced))
