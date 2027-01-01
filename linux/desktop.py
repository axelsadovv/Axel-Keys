#!/usr/bin/python3
"""GTK frontend for Axel Keys on Linux."""
import os, sys, time, signal, struct, resource, fcntl
import json,tempfile,threading,shutil,subprocess
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import gi
gi.require_version('Gtk','3.0')
from gi.repository import Gtk, Gdk, GLib, Gio, GdkPixbuf
import cairo

BASE=Path(__file__).resolve().parent
sys.path.insert(0,str(BASE))
from app_rules import Rules
from screen import Screen,CONFIG,W,H,MAX_W
from bridge import Session, Channel, Axel, NAME, WORD, CONTEXT, display, shortcut
from sounds import Sounds
import learning
import updates
from app_rules import LAUNCHER

def renderer():
    # Only where the window cannot share its picture: plain shapes, no glass.
    from soft_render import Renderer
    return Renderer()

VK={
    'Tab':9,'Return':13,'KP_Enter':13,'Escape':27,'BackSpace':8,
    'Delete':46,'Home':36,'End':35,'Left':37,'Up':38,'Right':39,'Down':40,
    'Page_Up':33,'Page_Down':34,'Insert':45,'space':32,
    'Shift_L':16,'Shift_R':16,'Control_L':17,'Control_R':17,
    'Alt_L':18,'Alt_R':18,'Super_L':91,'Super_R':92,'ISO_Level3_Shift':18,
}
# Codes of what is pressed in the window, see gui/src/host.rs.
TOGGLE,OWN_CHOOSE,OWN_REMOVE,UPDATE,QUIT,ENABLE=30,31,32,33,34,35
# The keys that take a suggestion, as the window names them: Tab, the right arrow, the right Alt.
ACCEPT=((9,'Tab'),(-39,'→'),(-18,'Alt R'))
# How soon to try again after a failed connection, seconds.
RETRY=(2,5,15,30)

def language(choice=0,env=os.environ):
    """'ru' or 'en': the person's choice in the window, else the language of the system."""
    if choice in (1,2):return 'ru' if choice==1 else 'en'
    lang=next((env[k] for k in ('LC_ALL','LC_MESSAGES','LANG') if env.get(k)),'ru')
    return 'en' if lang.lower().startswith('en') else 'ru'

def saved_language():
    try:return language(int(json.loads(CONFIG.read_text())['scalars'][840:842],16))
    except (OSError,ValueError,KeyError,TypeError):return language()

def input_hint(env,wayland,kwinrc=''):
    """What keeps some programs away from IBus, as (ru, en), or None."""
    if wayland:
        if 'KDE' not in env.get('XDG_CURRENT_DESKTOP','').upper():return None
        chosen=[line for line in kwinrc.splitlines() if line.startswith('InputMethod')]
        if any('ibus' in line.lower() for line in chosen):return None
        return ('KDE не отдаёт набор в IBus. Откройте «Параметры системы → Клавиатура → Виртуальная клавиатура», выберите IBus Wayland и войдите в систему заново.',
                'KDE does not hand typing to IBus. Open System Settings → Keyboard → Virtual Keyboard, choose IBus Wayland and log in again.')
    qt=env.get('QT_IM_MODULE','')=='ibus' or 'ibus' in env.get('QT_IM_MODULES','').split(';')
    if qt and '@im=ibus' in env.get('XMODIFIERS',''):return None
    lines='export GTK_IM_MODULE=ibus\nexport QT_IM_MODULE=ibus\nexport XMODIFIERS=@im=ibus'
    return ('Часть программ (Telegram, приложения Qt и KDE, старые программы X11) не подключается к IBus. Добавьте в файл ~/.xprofile три строки и войдите в систему заново:\n'+lines,
            'Some programs (Telegram, Qt and KDE applications, old X11 programs) do not connect to IBus. Add three lines to ~/.xprofile and log in again:\n'+lines)

def diagnose(run=subprocess.run,which=shutil.which,kernel=Path('/proc/sys'),own=Path('/opt/axel-keys/bwrap')):
    """Why the sandbox of the engine does not start, as (ru, en) with what to do; None if it does."""
    bwrap=str(own) if own.is_file() else which('bwrap')
    if not bwrap:
        commands='sudo apt install bubblewrap  ·  sudo dnf install bubblewrap  ·  sudo pacman -S bubblewrap'
        return ('Не установлен bubblewrap, песочница, в которой работает Axel Keys. Установите его:\n'+commands,
                'bubblewrap, the sandbox Axel Keys runs in, is not installed. Install it:\n'+commands)
    try:
        trial=run([bwrap,'--unshare-all','--unshare-user','--ro-bind','/','/','--','/bin/true'],
                  stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=10)
    except (OSError,subprocess.SubprocessError) as exc:
        return (f'bubblewrap не запускается: {exc}',f'bubblewrap does not start: {exc}')
    if not trial.returncode:return None
    def value(name):
        try:return (kernel/name).read_text().strip()
        except OSError:return ''
    if value('kernel/apparmor_restrict_unprivileged_userns')=='1':
        return ('AppArmor не даёт запустить песочницу. Установите Axel Keys пакетом .deb: в нём есть нужное разрешение.\nsudo apt install ./AxelKeys-linux-amd64.deb',
                'AppArmor does not let the sandbox start. Install Axel Keys from the .deb package: it brings the permission needed.\nsudo apt install ./AxelKeys-linux-amd64.deb')
    for name,wrong,command in (('kernel/unprivileged_userns_clone','0','sudo sysctl -w kernel.unprivileged_userns_clone=1'),
                               ('user/max_user_namespaces','0','sudo sysctl -w user.max_user_namespaces=15000')):
        if value(name)==wrong:
            return ('В системе выключены пространства имён пользователей, без них песочница не работает. Включите:\n'+command,
                    'User namespaces are switched off, and the sandbox needs them. Switch them on:\n'+command)
    said=trial.stderr.decode('utf-8','replace').strip().splitlines()
    said=said[0][:200] if said else str(trial.returncode)
    return ('Система не даёт запустить песочницу bubblewrap: '+said,'The system does not let the bubblewrap sandbox start: '+said)

class AxelWindow(Gtk.Window):
    def __init__(self,path=CONFIG,silent=False):
        Gtk.Window.__init__(self, title='Axel Keys')
        self.rules=Rules(path.with_name('rules.json'))
        self.set_decorated(False)
        # A minimal GTK installation may lack the gdk-pixbuf MIME cache.
        icon=cairo.ImageSurface.create_from_png(str(BASE/'axel.png'))
        self.set_icon(Gdk.pixbuf_get_from_surface(icon,0,0,icon.get_width(),icon.get_height()))
        screen=self.get_display()
        if 'Wayland' not in type(screen).__name__ and screen.get_default_seat():
            self.set_position(Gtk.WindowPosition.CENTER)
        monitor=screen.get_primary_monitor() or screen.get_monitor(0)
        area=monitor.get_workarea() if monitor else None
        self.workarea=(area.width,area.height) if area else None
        self.area=Gtk.DrawingArea()
        self.area.set_can_focus(True)
        self.area.set_size_request(650,445)
        self.area.add_events(Gdk.EventMask.POINTER_MOTION_MASK|Gdk.EventMask.SCROLL_MASK|
                        Gdk.EventMask.SMOOTH_SCROLL_MASK|Gdk.EventMask.BUTTON_PRESS_MASK|
                        Gdk.EventMask.BUTTON_RELEASE_MASK|Gdk.EventMask.LEAVE_NOTIFY_MASK)
        self.add(self.area)
        self.local_only=('Wayland' in type(self.get_display()).__name__ or
                         os.environ.get('XDG_SESSION_TYPE','').lower()=='wayland' or
                         bool(os.environ.get('WAYLAND_DISPLAY')))
        self.desk=None
        if self.local_only:
            try:
                from wayland import Desk
                self.desk=Desk();self.local_only=False
            except Exception as error:print('Axel Keys: Wayland:',type(error).__name__,file=sys.stderr)
        # Not on screen: the switch of the window is drawn by the window itself. This is its
        # state for the tray and the tests.
        self.toggle=Gtk.Button();self.toggle.set_sensitive(not self.local_only)
        self.toggle.connect('clicked',self.user_toggle)
        self.area.connect('draw',self.draw)
        self.area.connect('motion-notify-event',self.motion)
        self.area.connect('button-press-event',self.button)
        self.area.connect('button-release-event',self.release)
        self.area.connect('scroll-event',self.scroll)
        self.area.connect('key-press-event',self.key)
        self.area.connect('key-release-event',self.release_key)
        self.area.connect('leave-notify-event',self.leave)
        self.connect('delete-event',self.close)
        self.connect('key-press-event',self.window_key)
        self.connect('notify::is-active',self.focus_changed)
        self.x=self.y=0;self.held=0;self.surface=None;self.dead=False
        self.session=None;self.busy=False;self.demo=False;self.text='';self.scale=1
        self.composer=None;self.last_retry=0;self.lost=0
        # Why input is not connected (ru, en), when to try again, and whether the person has
        # chosen another input method for now.
        self.reason=None;self.fails=0;self.retry_at=0;self.held_off=False;self.hint=None
        self.note_text=None;self.note_seq=0;self.update_text=None;self.suggestion='';self.sent=None
        self.own_name='';self.own_seq=0;self.learning=False;self.news='';self.looking=False;self.typed=0
        self.pasting=False;self.sent_scale=1000;self.sent_at=(0,0);self.last_full=0;self.hand=False
        self.backing=(.05,.05,.05);self.size_chosen=None
        self.tray=None
        self.active=0;self.delta=0
        self.frame_key=None;self.waiting_atlas=None;self.timer=0;self.next_tick=0;self.again=None
        self.clock_id=0;self.last_clock=0
        self.paint_pool=ThreadPoolExecutor(max_workers=1,thread_name_prefix='AxelCairo')
        self.painting=False;self.pending_frame=None
        fg=self.get_style_context().get_color(Gtk.StateFlags.NORMAL)
        os.environ['AXEL_UI_THEME']='light' if fg.red+fg.green+fg.blue<1.5 else 'dark'
        self.screen=Screen(path);self.renderer=None if self.screen.picture else renderer();self.photo=False;self.fresh=False;self.undrawn=False
        self.screen.paste=self.clipboard_text
        self.picture_path=path.with_name('background.bgra')
        if self.picture_path.is_file() and 8<self.picture_path.stat().st_size<=8+2048*2048*4:
            blob=self.picture_path.read_bytes();w,h=struct.unpack_from('<II',blob)
            if 0<min(w,h) and max(w,h)<=2048 and len(blob)==8+w*h*4:
                self.set_photo(w,h,blob[8:])
        self.audio=Sounds(silent);self.channel=None
        # The person's own key sound, a copy next to the settings.
        self.own_file=path.with_name('own.wav')
        if self.own_file.is_file():
            try:
                self.audio.custom(str(self.own_file))
                name=self.own_file.with_suffix('.txt')
                self.own_name=(name.read_text('utf-8')[:60] if name.is_file() else '') or 'WAV'
            except (OSError,ValueError):pass
        self.layerfile=path.with_name('suggestions.layer')
        try:self.layer=learning.read(self.layerfile);self.layer_error=False
        except (OSError,ValueError):self.layer=None;self.layer_error=True
        self.use_layer(self.layer,False)
        self.daily=path.with_name('counters.json');self.stats={};self.modified=set()
        if self.daily.exists():
            stored=json.loads(self.daily.read_text())
            for k,values in stored.items():
                if (10000<=int(k)<=100000 and type(values)==list and len(values) in (4,5)
                    and all(type(v)==int and 0<=v<=10000000 for v in values)):
                    self.stats[int(k)]=(values+[0])[:5];self.screen.counters(int(k),values)
        self.channel.count=self.count
        self.memory=path.with_name('input.on')
        self.apply_size()
        self.host_status()
        self.refresh(0,0,0,0,0)
        if self.layer_error:self.note('Не удалось прочитать личные веса. Работает исходная модель.',
                                      'The personal weights could not be read. The base model is in use.')
        self.label()
        self.schedule(30);GLib.timeout_add(1500,self.check)
        GLib.timeout_add_seconds(20,self.steady);GLib.timeout_add_seconds(30,self.look)
        GLib.timeout_add_seconds(updates.EVERY,lambda:self.look() or True);GLib.timeout_add_seconds(60,self.renew)
        # Connected to the other programs when it was last closed: do so again.
        if self.memory.exists() and not self.local_only:
            self.retry_at=time.monotonic()+1.2
            GLib.timeout_add(1200,lambda:not self.session and not self.busy and self.connect_input() or False)

    def tr(self,ru,en):
        raw=self.screen.state[0] if self.screen.state else None
        return en if language(raw[420] if raw else 0)=='en' else ru

    def note(self,ru,en):
        """A short message over the window."""
        self.note_text=(ru,en);self.note_seq+=1;self.label()

    def steady(self):
        updates.started();return False

    def look(self,*args):
        # Only this thread waits for the network.
        if self.looking or self.news or self.dead:return False
        self.looking=True
        if args:self.update_text=('Проверяю обновления…','Checking for updates…');self.label()
        def work():
            try:found=updates.update()
            except Exception:found=None
            GLib.idle_add(self.looked,found,bool(args))
        threading.Thread(target=work,daemon=True).start()
        return False

    def looked(self,found,asked):
        self.looking=False;self.news=found or ''
        if self.dead:return False
        if found:self.update_text=None
        elif asked:self.update_text=(('У вас последняя версия.','You have the latest version.') if found=='' else
            ('Не удалось проверить обновления. Попробуйте позже.','Could not check for updates. Try again later.'))
        self.label()
        return False

    def renew(self):
        # In a pause: the window is not in use and nothing was typed for two minutes.
        if self.dead:return False
        if self.news and not (self.is_active() or self.learning or self.busy) and time.monotonic()-self.typed>120:self.restart()
        return True

    def restart(self):
        self.again=self.shown_as()
        self.quit()

    def shown_as(self):
        """The arguments that start a new copy with its window as this one has it."""
        state=self.get_window().get_state() if self.get_window() else 0
        return ['--hidden'] if not self.get_visible() else ['--autostart'] if state & Gdk.WindowState.ICONIFIED else []

    def use_layer(self,data,save=True):
        new=Channel()
        try:
            new.ready=new.receive(6)=='READY'
            if not new.ready:raise OSError('model')
            learning.install(new,data)
            new.audio=self.play;new.count=self.count;new.pause=self.pause;new.rules=self.rules;new.on_word=self.word
            if self.screen.state:new.configure(*self.screen.state)
            if save:learning.save(self.layerfile,data)
        except Exception:
            new.stop();raise
        old=self.channel;self.channel=Axel.channel=new;self.layer=data
        if old:old.stop()

    def teaching(self,*args):
        if self.learning or self.dead:return
        if self.layer_error:
            self.note('Файл suggestions.layer повреждён. Перезапись отключена.','The file suggestions.layer is damaged and will not be overwritten.');return
        tr=self.tr
        dialog=Gtk.Dialog(title=tr('Личные подсказки','Personal suggestions'),transient_for=self,modal=True)
        dialog.set_default_size(620,370);area=dialog.get_content_area();area.set_spacing(10);area.set_border_width(14)
        title=(tr('Используется личная модель.','Your own model is in use.') if self.layer else
               tr('Используется исходная модель.','The base model is in use.'))
        area.add(Gtk.Label(xalign=0,wrap=True,label=title+'\n'+tr(
            'Введите примеры фраз, каждую с новой строки. До 200 строк, всего до 32 КиБ.\nОбучение идёт на компьютере. Сохраняются числовые веса.\nНе используйте пароли, личные или конфиденциальные данные.',
            'Type example phrases, one per line. Up to 200 lines, 32 KiB in all.\nTraining runs on this computer. Only numbers are kept.\nDo not use passwords or personal or confidential text.')))
        field=Gtk.TextView(wrap_mode=Gtk.WrapMode.WORD_CHAR)
        field.set_input_hints(Gtk.InputHints.NO_SPELLCHECK)
        scroll=Gtk.ScrolledWindow();scroll.add(field);area.pack_start(scroll,True,True,0)
        error=Gtk.Label(xalign=0);area.add(error)
        if self.layer:dialog.add_button(tr('Вернуть исходную','Restore the base one'),2)
        if self.layerfile.with_suffix('.prev').is_file():dialog.add_button(tr('Предыдущие веса','Previous weights'),3)
        dialog.add_button(tr('Отмена','Cancel'),Gtk.ResponseType.CANCEL);dialog.add_button(tr('Обучить и сохранить','Train and save'),1)
        dialog.show_all();field.grab_focus();buf=field.get_buffer()
        while True:
            result=dialog.run()
            if result!=1:break
            try:batch=learning.prepare(buf.get_text(*buf.get_bounds(),False));break
            except ValueError:error.set_text(tr('Нужны непустые строки до 1024 байт каждая, всего до 32 КиБ.','Lines must not be empty: up to 1024 bytes each, 32 KiB in all.'))
        buf.set_text('');dialog.destroy();self.area.grab_focus()
        if self.dead:return
        if result in (2,3):
            try:
                self.use_layer(None if result==2 else learning.read(self.layerfile.with_suffix('.prev')))
                self.note(*(('Исходная модель восстановлена.','The base model is back.') if result==2 else
                            ('Предыдущие веса восстановлены.','The previous weights are back.')))
            except Exception:self.note('Не удалось сменить модель. Продолжаю с прежней.','The model could not be changed. The old one stays.')
        elif result==1:self.start_learning(batch)

    def start_learning(self,batch):
        if self.learning or self.dead:return
        self.learning=True;self.label()
        def worker():
            try:result=learning.train(batch,self.layer)
            except Exception:result=None
            GLib.idle_add(self.learned,result)
        threading.Thread(target=worker,daemon=True).start()

    def learned(self,result):
        if self.dead:return False
        self.learning=False
        kept=('Ошибка обучения. Сохранена прежняя модель.','Training failed. The old model stays.')
        if result is None:self.note(*kept)
        elif result[0] is None:self.note('Модель не приняла изменения. Попробуйте больше разных фраз.','The model took nothing from this. Try more varied phrases.')
        else:
            try:self.use_layer(result[0]);self.note('Личные подсказки обновлены и сохранены.','Your suggestions are updated and saved.')
            except Exception:self.note(*kept)
        return False

    def word(self):
        self.typed=time.monotonic()
        day=int(time.time()//86400);self.modified.add(day)
        self.stats.setdefault(day,[0]*5)[4]+=1

    def count(self,suggest,extra,undo=False):
        day=int(time.time()//86400)
        values=self.stats.setdefault(day,[0]*5);self.modified.add(day)
        if not suggest and not undo:
            try:self.audio.correct()
            except Exception:self.note('Не удалось воспроизвести сигнал.','The chime could not be played.')
        sign=-1 if undo else 1
        index=2 if suggest else 0
        values[index]=max(0,values[index]+sign)
        if undo and not suggest:values[1]+=1
        values[3]=max(0,values[3]+sign*max(0,extra))

    def flush(self):
        if not self.modified:return
        for day in self.modified:self.screen.counters(day,self.stats[day])
        try:
            with tempfile.NamedTemporaryFile(mode='w',dir=self.daily.parent,delete=False) as f:
                json.dump(self.stats,f)
            os.replace(f.name,self.daily)
            self.modified.clear()
        except OSError:self.note('Не удалось сохранить статистику.','The counts could not be saved.')

    def wanted(self):
        """Input is on, or will be as soon as it can be connected: the program stays."""
        return not self.local_only and bool(self.session or self.memory.exists() and not self.held_off)

    def input_state(self):
        """How input to other programs is, for the window: a word and the whole sentence."""
        tr=self.tr
        if self.local_only:
            return 'no',tr('Здесь ввод в другие программы недоступен. Для Wayland нужны служба специальных возможностей (at-spi2) и её модуль для Python.',
                           'Input to other programs is unavailable here. Wayland needs the accessibility service (at-spi2) and its Python module.')
        if self.session and self.lost:
            left=max(0,int(30-(time.monotonic()-self.last_retry))+1)
            return 'wait',(tr(f'Связь с IBus прервана, повтор через {left} с',f'The connection to IBus is lost, trying again in {left} s') if left else
                           tr('Связь с IBus прервана, проверяю','The connection to IBus is lost, checking'))
        if self.session and self.busy:return 'wait',tr('Подключаю IBus…','Connecting to IBus…')
        if self.channel.options.get('paused') and self.session:return 'paused',tr('Автоисправление на паузе','Autocorrect is paused')
        if self.session:
            return 'on',tr('Исправления работают в других программах. F8 исправляет слово, Shift+Пробел пропускает его. Закрытое окно прячется, исправления продолжаются.',
                           'Corrections work in other programs. F8 fixes the word, Shift+Space leaves it. A closed window hides and corrections go on.')
        why=tr(*self.reason) if self.reason else ''
        if self.memory.exists() and not self.held_off:
            return 'wait',tr('Пока не подключилось, повторю сам.','Not connected yet, will try again by itself.')+(' '+why if why else '')
        return 'off',why or tr('Выключено: исправляется только текст в окне Axel Keys','Off: only text in the Axel Keys window is corrected')

    def label(self):
        """Tell the window and the tray how things are; only what has changed is sent."""
        if self.dead or self.pasting or not self.screen.state:return
        state,text=self.input_state();tr=self.tr
        heard=self.screen.state[0]
        sound=(tr('Не открылся звуковой выход. Проверьте PipeWire или PulseAudio и модули GStreamer (base и good).',
                  'The sound output did not open. Check PipeWire or PulseAudio and the GStreamer plugins (base and good).')
               if self.audio.error and (heard[408] or heard[409]) else '')
        data=dict(state=state,text=text,hint=tr(*self.hint) if self.hint and self.wanted() else '',
                  news=self.news,update=tr(*self.update_text) if self.update_text else '',sound=sound,
                  suggest=self.suggestion,note=tr(*self.note_text) if self.note_text else '',note_seq=self.note_seq,
                  own=self.own_name,own_seq=self.own_seq,teaching=self.learning)
        if data!=self.sent:
            try:self.screen.host(data)
            except OSError:return self.fail(tr('Ошибка связи с окном Axel Keys.','Lost the connection to the Axel Keys window.'))
            self.sent=data;self.schedule(1)
        if self.tray:
            paused=self.channel.options.get('paused')
            for item,name in zip(self.tray_items,(tr('Открыть Axel Keys','Open Axel Keys'),
                    tr('Продолжить исправления','Resume corrections') if paused else tr('Пауза','Pause'),
                    tr('Отключить ввод Linux','Turn Linux input off'),tr('Выйти','Quit'))):
                item.set_label(name)
            self.tray.set_tooltip_text('Axel Keys · '+text)

    def restore(self,*args):
        """The second start of the program and the tray: the window comes back."""
        if not self.dead:
            self.show_all();self.deiconify();self.present();self.area.grab_focus();self.schedule(1)

    def tray_visible(self,visible):
        # The icon is only a status/control for an explicitly enabled IBus session.
        if visible and not self.tray:
            try:
                gi.require_version('XApp','1.0')
                from gi.repository import XApp
                icon=XApp.StatusIcon.new();icon.set_name('axel-keys-desktop')
                icon.set_icon_name(str(BASE/'axel.png'));icon.connect('activate',self.restore)
                menu=Gtk.Menu();self.tray_items=[]
                for action in (self.restore,self.pause,self.user_toggle,self.quit):
                    item=Gtk.MenuItem(label='Axel Keys');menu.append(item);self.tray_items.append(item)
                    item.connect('activate',lambda _,fn=action:fn())
                menu.show_all();icon.set_secondary_menu(menu)
                self.tray_menu=menu;self.tray=icon
            except (ImportError,ValueError,GLib.Error,AttributeError):return
        if self.tray:self.tray.set_visible(visible)

    def user_toggle(self,*args):
        """The person turns input on or off. Only this forgets that it was on."""
        if self.local_only or self.busy or self.dead:return
        self.area.grab_focus()
        on=bool(self.session) or self.memory.exists() and not self.held_off
        self.held_off=False;self.fails=0;self.reason=None
        if not on:return self.connect_input()
        self.memory.unlink(missing_ok=True)
        if self.session:self.disconnect_input()
        else:self.label()

    def enable_input(self):
        if not self.session or self.held_off:
            self.held_off=False
            if not self.session and not self.busy:self.connect_input()

    def connect_input(self):
        if self.local_only or self.busy or self.dead or self.session:return
        self.busy=True;self.toggle.set_sensitive(False)
        try:
            if not Axel.x11:Axel.x11=self.desk or display.Display()
            self.session=Session();self.session.register();self.session.switch(NAME,self.attached)
        except Exception as exc:
            # The engine says why in both languages, see bridge.Trouble.
            self.reason=((exc.ru,exc.en) if hasattr(exc,'en') else
                         ('Не удалось подключить IBus. Выберите обычную раскладку XKB.','Could not connect to IBus. Choose a plain XKB layout.'))
            self.attached(False)
        self.label()

    def disconnect_input(self):
        """Leave IBus for now. input.on stays: whether to come back is decided by the caller."""
        self.busy=True;self.toggle.set_sensitive(False)
        self.stop_composer();self.session.disconnect(self.detached)

    def attached(self,ok):
        if self.dead or not ok:
            if not ok and not self.reason:
                self.reason=('Не удалось подключить IBus. Выберите обычную раскладку XKB.','Could not connect to IBus. Choose a plain XKB layout.')
            if not ok:self.fails+=1
            if self.session:self.session.disconnect(self.detached)
            else:self.detached()
            return
        self.lost=0;self.fails=0;self.reason=None;self.memory.touch(mode=0o600);self.session.on=self.rules.reconnect
        self.configure_composer()
        self.tray_visible(True)
        self.toggle.set_sensitive(True);self.busy=False
        try:kwinrc=(Path(os.environ.get('XDG_CONFIG_HOME') or Path.home()/'.config')/'kwinrc').read_text('utf-8','replace')
        except OSError:kwinrc=''
        self.hint=input_hint(os.environ,bool(self.desk),kwinrc)
        self.label()
        self.host_status()

    def detached(self):
        self.stop_composer()
        # One bus serves every connection: an abandoned one must not stay subscribed to it.
        try:self.session.bus.disconnect(self.session.watch)
        except (AttributeError,TypeError,GLib.Error):pass
        self.session=None;self.busy=False;self.lost=0;self.last_retry=0
        self.tray_visible(False)
        if self.dead:Gtk.main_quit();return
        self.retry_at=time.monotonic()+RETRY[min(max(self.fails-1,0),len(RETRY)-1)]
        self.channel.feedback_reset()
        self.toggle.set_sensitive(True);self.label()
        self.host_status()
        # Turned off from the tray while hidden: nothing keeps the program out of sight.
        # Another input method chosen: no window jumps up over the person's typing.
        if not self.get_visible() and not self.wanted() and not self.held_off and self.sent is not None:self.restore()

    def stop_composer(self):
        if self.composer:self.composer.close();self.composer=None

    def configure_composer(self):
        if not self.session or self.lost or not self.rules.opencode:self.stop_composer();return
        if self.composer:return
        from prompt_ipc import Composer
        try:self.composer=Composer(self,Axel.x11)
        except OSError:pass

    def host_status(self,new_photo=False):
        if self.dead or self.pasting:return
        try:
            pages=0
            for pid in (os.getpid(),self.screen.p.pid,self.channel.proc.pid):
                pages+=int(Path('/proc/%d/statm'%pid).read_text().split()[1])
            mb=pages*os.sysconf('SC_PAGE_SIZE')//1048576
        except (OSError,ValueError,IndexError):mb=0
        try:
            self.screen.notify(-1005,self.photo,new_photo,bool(self.session and not self.busy and not self.lost),mb)
            self.screen.notify(-1004,self.is_maximized(),0,self.is_active())
        except OSError:self.fail(self.tr('Ошибка связи с интерфейсом.','Lost the connection to the interface.'))

    def check(self):
        if self.dead:return False
        if self.pasting:return True
        self.host_status()
        if self.modified:
            try:self.flush()
            except (OSError,EOFError):self.fail(self.tr('Ошибка связи с окном Axel Keys.','Lost the connection to the Axel Keys window.'));return False
        if self.channel.proc.poll() is not None or not self.channel.ready:
            self.fail(self.tr('Ядро исправлений остановлено.','The correction engine has stopped.'));return False
        if self.session and not self.busy:
            try:name=self.session.name()
            except GLib.Error:name=''
            if name==NAME:
                if self.lost:
                    self.lost=0;self.configure_composer()
            # No engine at all is IBus restarting, never a choice of the person.
            # A plain layout is the desktop changing the layout, maybe before we heard of it.
            elif not name or self.rules.reconnect and name.startswith('xkb:'):
                self.lost+=1
                if self.lost==1:self.stop_composer()
                # While the cooldown is active, keep the session available for
                # explicit cancellation. A second reset used to detach for good.
                if self.lost>=2 and name and time.monotonic()-self.last_retry>=30:
                    self.last_retry=time.monotonic();self.busy=True;self.toggle.set_sensitive(False)
                    if self.session.bus.is_connected() and self.session.conn and not self.session.conn.is_closed():
                        self.session.switch(NAME,self.attached)
                    else:
                        self.stop_composer()
                        try:self.session.bus.disconnect(self.session.watch)
                        except (AttributeError,TypeError,GLib.Error):pass
                        self.session=None;self.busy=False;self.connect_input()
                # IBus itself is gone: connect again later.
                elif not name and self.lost>=40:
                    self.reason=('IBus не отвечает.','IBus does not answer.');self.fails+=1;self.disconnect_input()
            else:
                # The person has taken another input method: do not take it back.
                self.held_off=True
                self.reason=('Выбран другой метод ввода, поэтому Axel Keys отошёл в сторону. Включите снова, когда нужно.',
                             'Another input method was chosen, so Axel Keys stepped aside. Turn it on again when you like.')
                self.disconnect_input()
        elif (not self.session and not self.busy and not self.held_off and not self.local_only
                and self.memory.exists() and time.monotonic()>=self.retry_at):
            self.connect_input()
        self.label()
        return True

    def play(self,large=False,preview=False):
        try:self.audio.play(large,preview)
        except Exception:self.note('Не удалось воспроизвести звук клавиши.','The key sound could not be played.')

    def sound_dialog(self,*args):
        tr=self.tr
        dlg=Gtk.FileChooserDialog(title=tr('Свой звук клавиш: PCM WAV до 3 секунд','Your own key sound: PCM WAV up to 3 seconds'),transient_for=self,action=Gtk.FileChooserAction.OPEN)
        dlg.set_local_only(True);dlg.add_buttons(tr('Отмена','Cancel'),Gtk.ResponseType.CANCEL,tr('Выбрать','Choose'),1)
        fmt=Gtk.FileFilter();fmt.set_name('WAV');fmt.add_pattern('*.[Ww][Aa][Vv]');dlg.add_filter(fmt)
        result=dlg.run();path=dlg.get_filename();dlg.destroy()
        if result==1 and path:self.own_sound(Path(path))
        self.area.grab_focus()

    def own_sound(self,path):
        """Take a WAV as the person's own set and keep a copy; None removes it."""
        text=self.own_file.with_suffix('.txt')
        if path is None:
            self.audio.custom(None);self.own_name=''
            self.own_file.unlink(missing_ok=True);text.unlink(missing_ok=True)
            return self.label()
        try:
            self.audio.custom(str(path))
        except (OSError,ValueError):
            return self.note('Не удалось открыть WAV. Нужен PCM WAV до 3 секунд.','The WAV could not be opened. It has to be a PCM WAV of up to 3 seconds.')
        self.own_name=''.join(c for c in path.stem if c.isprintable())[:60] or 'WAV'
        try:
            with tempfile.NamedTemporaryFile(dir=self.own_file.parent,delete=False) as f:f.write(path.read_bytes())
            os.replace(f.name,self.own_file);text.write_text(self.own_name,'utf-8')
        except (OSError,UnicodeError):self.note('Не удалось сохранить копию звука: он будет только до закрытия.','The sound could not be copied: it lasts only until the program closes.')
        self.own_seq+=1;self.label()

    def set_photo(self,w,h,data):
        if self.renderer:self.paint_pool.submit(self.renderer.set_photo,w,h,data).result()
        else:self.screen.photo(w,h,data or b'')
        self.photo=data is not None

    def look_dialog(self,name=None,data=None):
        """Save a look of the interface to a file, or read one."""
        saving=data is not None
        tr=self.tr
        dlg=Gtk.FileChooserDialog(title=tr('Сохранить вид','Save the look') if saving else tr('Загрузить вид','Load a look'),transient_for=self,
            action=Gtk.FileChooserAction.SAVE if saving else Gtk.FileChooserAction.OPEN)
        dlg.set_local_only(True);dlg.add_buttons(tr('Отмена','Cancel'),0,tr('Сохранить','Save') if saving else tr('Выбрать','Choose'),1)
        filt=Gtk.FileFilter();filt.set_name(tr('Вид Axel Keys','Axel Keys look'));filt.add_pattern('*.axellook');dlg.add_filter(filt)
        if saving:
            dlg.set_do_overwrite_confirmation(True)
            dlg.set_current_name(''.join('_' if c in '/\\' else c for c in name).lstrip('.')+'.axellook')
        answer=dlg.run();path=dlg.get_filename();dlg.destroy()
        if answer!=1 or not path:return self.screen.notify(-1009,button=0)
        path=Path(path)
        if saving:
            try:
                with tempfile.NamedTemporaryFile(dir=path.parent,delete=False) as f:f.write(data)
                os.replace(f.name,path);state=2
            except OSError:state=4
            return self.screen.notify(-1009,button=state)
        try:
            with path.open('rb') as f:data=f.read(65537)
        except OSError:data=b''
        # Too long, empty or foreign: the window says so and changes nothing.
        self.screen.look_file(data if len(data)<=65536 else b'')

    def load_photo(self,path):
        if not path.is_file() or path.stat().st_size>24*1024**2:raise ValueError('file')
        fmt,w,h=GdkPixbuf.Pixbuf.get_file_info(str(path))
        if not fmt or fmt.get_name() not in ('jpeg','png','bmp','webp','gif') or not 0<w*h<=40000000:raise ValueError('image')
        scale=min(1,2048/max(w,h))
        image=GdkPixbuf.Pixbuf.new_from_file_at_scale(str(path),max(1,int(w*scale)),max(1,int(h*scale)),True).apply_embedded_orientation()
        w,h=image.get_width(),image.get_height()
        surface=cairo.ImageSurface(cairo.FORMAT_ARGB32,w,h);ctx=cairo.Context(surface)
        ctx.set_source_rgb(.06,.06,.06);ctx.paint();Gdk.cairo_set_source_pixbuf(ctx,image,0,0);ctx.paint();surface.flush()
        data=bytes(surface.get_data())
        with tempfile.NamedTemporaryFile(dir=self.picture_path.parent,delete=False) as f:
            f.write(struct.pack('<II',w,h));f.write(data)
        self.set_photo(w,h,data);os.replace(f.name,self.picture_path)
        self.host_status(True);self.frame_key=None

    def action(self,code):
        if self.dead:return False
        tr=self.tr
        try:
            if code==1:self.teaching()
            elif code==2:
                if self.rules.dialog(self,tr):self.configure_composer()
                if not self.rules.feedback:self.channel.feedback_reset()
            elif code==3:
                dlg=Gtk.FileChooserDialog(title=tr('Фон: уменьшенная копия сохранится в Axel Keys','Background: a smaller copy is kept by Axel Keys'),transient_for=self,action=Gtk.FileChooserAction.OPEN)
                dlg.set_local_only(True);dlg.add_buttons(tr('Отмена','Cancel'),0,tr('Выбрать','Choose'),1)
                filt=Gtk.FileFilter();filt.set_name(tr('Изображения','Pictures'))
                for ext in ('jpeg','png','bmp','webp','gif'):filt.add_mime_type('image/'+ext)
                dlg.add_filter(filt);answer=dlg.run();path=dlg.get_filename();dlg.destroy()
                if answer==1 and path:self.load_photo(Path(path))
            elif code==4:
                if self.picture_path.exists():Gio.File.new_for_path(str(self.picture_path)).trash(None)
                self.set_photo(0,0,None);self.host_status();self.frame_key=None
            elif code==5:self.audio.correct(preview=True)
            elif code==6:Gtk.show_uri_on_window(self,'https://t.me/AxelTech9',Gdk.CURRENT_TIME)
            elif code==7 and not self.layer_error and not self.learning:
                dlg=Gtk.MessageDialog(transient_for=self,modal=True,text=tr('Вернуть исходные подсказки?','Restore the base suggestions?'))
                dlg.add_buttons(tr('Отмена','Cancel'),Gtk.ResponseType.CANCEL,tr('Вернуть','Restore'),Gtk.ResponseType.OK)
                dlg.format_secondary_text(tr('Предыдущие веса можно восстановить в разделе «Дообучать подсказки».',
                                             'The previous weights can be restored under Train suggestions.'))
                answer=dlg.run();dlg.destroy()
                if answer==Gtk.ResponseType.OK and self.layer:self.use_layer(None)
            elif code==8:self.iconify()
            elif code==9:self.close()
            elif code==20:
                name,data=self.screen.file;self.screen.file=None;self.look_dialog(name,data)
            elif code==21:self.look_dialog()
            elif code==TOGGLE:self.user_toggle()
            elif code==ENABLE:self.enable_input()
            elif code==OWN_CHOOSE:self.sound_dialog()
            elif code==OWN_REMOVE:self.own_sound(None)
            elif code==UPDATE:
                if self.news:self.restart()
                else:self.look(True)
            elif code==QUIT:self.quit()
            elif 10<=code<=15:
                dlg=Gtk.ColorChooserDialog(title=tr('Выберите цвет','Choose a colour'),transient_for=self);dlg.set_use_alpha(False)
                answer=dlg.run();color=dlg.get_rgba();dlg.destroy()
                if answer==Gtk.ResponseType.OK:
                    rgb=[round(255*c) for c in (color.red,color.green,color.blue)]
                    self.screen.notify(-1006,*rgb,code-10)
        except Exception:self.note('Не удалось выполнить действие. Проверьте файл или настройки.','That did not work. Check the file or the settings.')
        if not self.dead:self.area.grab_focus();self.schedule(1)
        return False

    def wanted_scale(self):
        """Pixels of the screen to a point of the window, or 0 while its size is unknown."""
        a=self.area.get_allocation()
        if a.width<10 or a.height<10:return 0
        return max(.5,min(MAX_W/W,min(a.width/W,a.height/H)*self.area.get_scale_factor()))

    def sync_scale(self):
        # Drawn at the pixels of the screen, never stretched. The plain cairo fallback stays as it is.
        if self.renderer:return
        k=round(self.wanted_scale()*1000)
        if k and abs(k-self.sent_scale)>1:
            self.screen.notify(-1011,k);self.sent_scale=k

    def apply_size(self):
        """The size of the interface the person chose, the window with it, never beyond the screen."""
        look=self.screen.look.get('skin') if isinstance(self.screen.look,dict) else None
        size=look.get('size',1) if isinstance(look,dict) else 1
        size=min(1.5,max(.8,size)) if isinstance(size,(int,float)) else 1
        if size==self.size_chosen:return
        first=self.size_chosen is None;self.size_chosen=size
        width,height=round(W*size),round(H*size)
        if self.workarea:
            fit=min(1,(self.workarea[0]-24)/width,(self.workarea[1]-24)/height)
            width,height=max(650,round(width*fit)),max(445,round(height*fit))
        if first:self.set_default_size(width,height)
        elif not self.is_maximized():self.resize(width,height)

    def refresh(self,x,y,held,scroll,key,*,present=True):
        if self.dead or self.pasting:return
        try:
            self.flush()
            self.sync_scale()
            if present and not (held or scroll or key or self.held) and self.background_only(x,y):
                # Wayland tells nothing of a minimised window, but it does not ask it to draw
                # either: a background nobody sees is not painted.
                if self.undrawn:return
                self.screen.tick();self.shows_picture(present);return
            frame=self.screen.frame(int(x),int(y),int(held),int(scroll),int(key))
            self.sent_at=(x,y);self.last_full=time.monotonic()
            if self.screen.action:GLib.idle_add(self.action,self.screen.action)
            if self.screen.file:GLib.idle_add(self.action,20)
            if self.screen.card:
                surface=cairo.ImageSurface.create_for_data(bytearray(self.screen.card),cairo.FORMAT_ARGB32,1200,630,4800)
                image=Gdk.pixbuf_get_from_surface(surface,0,0,1200,630)
                Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD).set_image(image);self.screen.card=None
            data,atlas,t,light,px,py,eco=frame
            if self.screen.changed:
                self.channel.configure(*self.screen.state);self.audio.raw=self.screen.state[0];self.label()
            self.apply_size()
            self.point()
            if self.screen.preview:self.play(preview=True)
            self.home=self.screen.practice
            # Replacements can generate many WM_CHAR frames in the same GTK event.
            # Keep the most recent full atlas even if the intermediate frame is skipped.
            if self.renderer is None:
                self.shows_picture(present)
                return
            if atlas:self.waiting_atlas=atlas
            if not present:return
            raw=self.screen.state[0]
            signature=(data,light,px,py,eco,raw[14:84])
            still=eco or raw[14] or raw[22]!=0 or self.background_idle()
            if still and self.waiting_atlas is None and signature==self.frame_key:return
            self.frame_key=signature
            # Input events always reach Rust. If the GPU is behind, keep just the
            # newest complete scene and the last outstanding glyph atlas.
            self.pending_frame=(data,t,light,px,py,eco,raw)
            if not self.painting:self.submit_frame()
        except Exception as exc:
            self.fail(self.tr('Ошибка ядра Axel Keys: ','Axel Keys engine error: ')+type(exc).__name__)

    def background_only(self,x,y):
        """Nothing has happened since the last frame and only the silk moves: the page need not be built."""
        return bool(self.screen.picture is not None and self.screen.only and not self.screen.dirty
                    and (x,y)==self.sent_at and time.monotonic()>=self.active and time.monotonic()-self.last_full<1)

    def shows_picture(self,present):
        self.fresh|=self.screen.painted in (2,4)
        # A newer picture is still being painted: come back for it soon.
        if self.screen.painted in (3,4):self.schedule(30)
        if not present or not self.fresh:return
        # A copy: the window may draw the next picture while GTK shows this one.
        self.fresh=False
        w,h=self.screen.size
        data=bytearray(memoryview(self.screen.picture)[:w*h*4])
        self.backing_from(data,w)
        self.surface=cairo.ImageSurface.create_for_data(data,cairo.FORMAT_RGB24,w,h,w*4)
        self.undrawn=True;self.area.queue_draw()

    def backing_from(self,data,width):
        # Around a window of another shape goes the tone of the picture's corner, light or dark.
        at=(2*width+2)*4
        if len(data)>at+2:self.backing=(data[at+2]/255,data[at+1]/255,data[at]/255)

    def point(self):
        """A hand over what can be pressed, as on Windows."""
        if self.screen.hand!=self.hand and self.area.get_window():
            self.hand=self.screen.hand
            self.area.get_window().set_cursor(Gdk.Cursor.new_from_name(self.area.get_display(),'pointer') if self.hand else None)

    def submit_frame(self):
        data,t,light,px,py,eco,raw=self.pending_frame
        self.pending_frame=None;self.painting=True
        task=self.paint_pool.submit(self.renderer.draw,data,self.waiting_atlas,t,light,px,py,eco,raw)
        self.waiting_atlas=None
        task.add_done_callback(lambda job:GLib.idle_add(self.painted,job,priority=GLib.PRIORITY_HIGH_IDLE))

    def painted(self,job):
        self.painting=False
        if self.dead:return False
        try:
            self.surface=job.result()
            self.backing_from(self.surface.get_data(),self.surface.get_width())
            self.undrawn=True;self.area.queue_draw()
            if self.pending_frame is not None:self.submit_frame()
        except Exception as exc:self.fail(self.tr('Ошибка отрисовки: ','Drawing error: ')+type(exc).__name__)
        return False

    def background_idle(self):
        return not (self.held or self.is_active() or time.monotonic()<self.active)

    def animating(self):
        return bool(self.held or time.monotonic()<self.active or self.screen.wake==0)

    def pace(self):
        """Milliseconds until the next frame: what the window asked for, slower when nobody looks."""
        if self.animating():return 16
        wake=self.screen.wake
        if wake is None:return 300 if self.is_active() else 1000
        return max(16,min(wake,1000)) if self.is_active() else max(200,min(wake,1000))

    def focus_changed(self,*args):
        if not self.dead and not self.pasting:
            try:self.screen.notify(-1004,self.is_maximized(),0,self.is_active())
            except OSError:self.fail(self.tr('Ошибка связи с окном Axel Keys.','Lost the connection to the Axel Keys window.'))
        if self.is_active():self.schedule(1)

    def schedule(self,ms):
        if self.dead:return
        if self.clock_id:return
        if ms<=16 and self.get_mapped():
            if self.timer:GLib.source_remove(self.timer);self.timer=0
            self.clock_id=self.area.add_tick_callback(self.vsync)
            return
        due=time.monotonic()+ms/1000
        if self.timer:
            if self.next_tick<=due:return
            GLib.source_remove(self.timer)
        self.next_tick=due;self.timer=GLib.timeout_add(ms,self.tick)

    def vsync(self,widget,clock):
        if self.dead:return False
        if self.get_mapped() and not self.get_window().get_state() & Gdk.WindowState.ICONIFIED:
            now=clock.get_frame_time()
            # Avoid submitting at 144+ Hz on high-refresh monitors.
            if now-self.last_clock<(31000 if self.renderer else 15000):return True
            self.last_clock=now
            if not self.painting:self.refresh(self.x,self.y,self.held,0,0)
            if self.animating() or self.screen.painted in (3,4):return True
        self.clock_id=0;self.schedule(max(17,self.pace()))
        return False

    def tick(self):
        self.timer=0
        if self.dead:return False
        if not self.get_mapped() or self.get_window().get_state() & Gdk.WindowState.ICONIFIED:
            self.schedule(400)
        else:
            self.refresh(self.x,self.y,self.held,0,0)
            self.schedule(self.pace())
        return False

    def draw(self,area,ctx):
        self.undrawn=False
        width,height=area.get_allocated_width(),area.get_allocated_height()
        ctx.set_source_rgb(*self.backing);ctx.paint()
        if self.surface:
            sf=area.get_scale_factor()
            self.scale=min(width/W,height/H)
            # On a whole pixel of the screen, so that a picture of the right size is not blurred.
            self.left=round((width-W*self.scale)/2*sf)/sf
            self.top=round((height-H*self.scale)/2*sf)/sf
            self.surface.set_device_scale(self.surface.get_width()/(W*self.scale),self.surface.get_height()/(H*self.scale))
            ctx.translate(self.left,self.top)
            ctx.set_source_surface(self.surface,0,0);ctx.paint()
            k=self.wanted_scale()
            if not self.renderer and k and abs(round(k*1000)-self.sent_scale)>1:self.schedule(1)
        return True

    def leave(self,widget,event):
        if not self.held:
            self.x=self.y=-1000;self.active=time.monotonic()+.35;self.schedule(1)
        return False

    def position(self,event):
        self.x=int((event.x-getattr(self,'left',0))/self.scale)
        self.y=int((event.y-getattr(self,'top',0))/self.scale)
        self.active=time.monotonic()+.35
        self.schedule(1)

    def scroll(self,widget,event):
        # The practice line stays in use while the page is scrolled.
        self.position(event);self.demo=self.screen.practice
        if event.direction==Gdk.ScrollDirection.SMOOTH:self.delta-=event.delta_y
        else:self.delta+=1 if event.direction==Gdk.ScrollDirection.UP else -1
        step=int(self.delta);self.delta-=step
        if step:self.refresh(self.x,self.y,0,max(-8,min(8,step)),0)
        return True

    def motion(self,widget,event):
        self.position(event)
        return True

    def clipboard_text(self):
        # Read only when the window asks for it.
        self.pasting=True
        try:return Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD).wait_for_text()
        finally:self.pasting=False

    def button(self,widget,event):
        if event.button!=1 or event.type!=Gdk.EventType.BUTTON_PRESS:return True
        self.area.grab_focus();self.position(event);x,y=self.x,self.y
        if y<42:
            if x>=1030:self.close()
            elif x>=987:
                if self.is_maximized():self.unmaximize()
                else:self.maximize()
            elif x>=942:self.iconify()
            else:self.begin_move_drag(1,int(event.x_root),int(event.y_root),event.time)
            return True
        self.demo=False;self.text='';self.suggestion='';self.label()
        self.refresh(x,y,0,0,0,present=False)
        self.held=1
        self.refresh(self.x,self.y,1,0,0)
        return True

    def release(self,widget,event):
        if not self.held:return True
        self.position(event);self.held=0
        self.refresh(self.x,self.y,0,0,0)
        self.demo=self.screen.practice
        return True

    def release_key(self,widget,event):
        return True

    def window_key(self,widget,event):
        modifiers=event.state & Gtk.accelerator_get_default_mod_mask()
        if event.keyval==Gdk.KEY_F4 and modifiers==Gdk.ModifierType.MOD1_MASK:
            return self.close()
        return False

    def pause(self):
        if not self.dead:self.refresh(self.x,self.y,0,0,-1002)

    def key(self,widget,event):
        if event.state & Gtk.accelerator_get_default_mod_mask()==Gdk.ModifierType.CONTROL_MASK:
            # Ctrl+Backspace: the last word, as on Windows.
            if event.keyval==Gdk.KEY_BackSpace and not self.screen.capturing:
                self.active=time.monotonic()+.4;self.schedule(1)
                if self.demo and self.home:self.example(127)
                else:self.refresh(self.x,self.y,0,0,127)
                return True
            if event.keyval in (Gdk.KEY_f,Gdk.KEY_Cyrillic_a):self.refresh(self.x,self.y,0,0,6);return True
            if event.keyval in (Gdk.KEY_v,Gdk.KEY_Cyrillic_em):
                self.refresh(self.x,self.y,0,0,22);return True
        combo=shortcut(event.keyval,int(event.state))
        if combo:
            if self.screen.capturing:
                self.refresh(self.x,self.y,0,0,-4096-256*combo[1]-combo[0]);return True
            if self.channel.hotkey==combo:self.pause();return True
        if event.state&(Gdk.ModifierType.CONTROL_MASK|Gdk.ModifierType.MOD1_MASK|Gdk.ModifierType.SUPER_MASK):return False
        name=Gdk.keyval_name(event.keyval) or ''
        code=Gdk.keyval_to_unicode(event.keyval)
        if name in ('Tab','Return','KP_Enter','Escape','BackSpace'):key=VK[name]
        elif code and 32<=code<65536 and code!=127:
            key=code
        else:
            key=-VK.get(name,0)
            if not key and name.startswith('F') and name[1:].isdigit():
                key=-(111+int(name[1:]))
        if key:
            self.active=time.monotonic()+.4
            self.schedule(1)
            if key>0:self.play(key in (13,32))
            if self.demo and self.home:self.example(key)
            else:self.refresh(self.x,self.y,0,0,key)
        return True

    def example(self,key):
        def write(c):self.refresh(self.x,self.y,0,0,ord(c),present=False)
        o=self.channel.options;self.suggestion=''
        accept,shown=ACCEPT[o.get('accept',0)]
        match=WORD.search(self.text);explicit=key==accept
        if match and (key==32 or explicit or key==13 and o['fix_on_enter']):
            word=match[1];left=self.text[:-len(word)]
            ctx=CONTEXT.search(left);ctx=ctx[0] if ctx else ''
            edit=self.channel.ask(ctx,word,start=ctx==left,explicit=explicit) if not o['confirm'] or explicit else None
            old,result=(edit[:2] if edit else (word,None))
            if explicit and not result and o['suggest']:
                suffix=self.channel.ask(ctx,word,True)
                if suffix:result=word+suffix
            if result and len(result)<=80:
                for c in old:write('\b')
                for c in result:write(c)
                self.text=self.text[:-len(old)]+result
                if edit and edit[2] and self.rules.switch_layout and not self.local_only and self.is_active():
                    from layout import groups
                    try:
                        if not Axel.x11:Axel.x11=self.desk or display.Display()
                        groups.change(Axel.x11,edit[2])
                    except Exception:pass
                self.count(explicit and result.startswith(word),len(result)-len(old))
                if explicit:key=32
        self.refresh(self.x,self.y,0,0,key)
        if key==8:self.text=self.text[:-1]
        elif key==127:
            word=self.text.rstrip();self.text=word[:max(word.rfind(' '),-1)+1]
        elif key>=32:self.text=(self.text+chr(key))[-160:]
        # Shift for a capital and the like leave the word as it was.
        elif key not in (-16,-17,-18,-91,-92):self.text=''
        match=WORD.search(self.text)
        if match and o['suggest']:
            word=match[1];ctx=CONTEXT.search(self.text[:-len(word)])
            suffix=self.channel.ask(ctx[0] if ctx else '',word,True)
            if suffix:self.suggestion=shown+' → '+word+suffix
        self.label()

    def fail(self,text):
        if self.dead:return
        self.dead=True;self.error=text;self.was=self.shown_as()
        GLib.idle_add(self.finish)

    def close(self,*unused):
        """The cross, Esc and Alt+F4: the window hides while input is on, as on Windows."""
        if not self.dead:
            if self.wanted():self.hide()
            else:self.quit()
        return True

    def quit(self,*unused):
        if not self.dead:
            self.dead=True;self.finish()
        return True

    def finish(self):
        # A version that failed is not one that works, see launch.py.
        if not getattr(self,'error',None):updates.started()
        self.stop_composer()
        if self.timer:GLib.source_remove(self.timer);self.timer=0
        if self.clock_id:self.area.remove_tick_callback(self.clock_id);self.clock_id=0
        self.pending_frame=None;self.paint_pool.shutdown(wait=False,cancel_futures=True)
        self.tray_visible(False)
        try:self.flush()
        except (OSError,EOFError):pass
        self.hide();self.audio.stop();self.channel.stop();self.screen.close()
        if not self.busy:
            if self.session:self.session.disconnect(self.detached)
            else:Gtk.main_quit()
        return False

def main():
    os.umask(0o077)
    resource.setrlimit(resource.RLIMIT_CORE,(0,0))
    app=Gio.Application(application_id='local.AxelKeys.Desktop174')
    try:
        app.register(None)
        if app.get_is_remote():app.activate();return 0
    except GLib.Error:app=None
    CONFIG.parent.mkdir(mode=0o700,parents=True,exist_ok=True)
    lock=CONFIG.with_name('desktop.lock').open('a')
    try:fcntl.flock(lock,fcntl.LOCK_EX|fcntl.LOCK_NB)
    except BlockingIOError:return 0
    try:
        win=AxelWindow()
        if '--autostart' in sys.argv[1:]:win.iconify()
        # Restarted for an update while hidden: stay hidden.
        if '--hidden' in sys.argv[1:] and win.wanted():win.area.show()
        else:win.show_all();win.area.grab_focus()
        if app:app.connect('activate',win.restore)
        for sig in (signal.SIGTERM,signal.SIGINT):GLib.unix_signal_add(GLib.PRIORITY_DEFAULT,sig,win.quit)
        Gtk.main();error=getattr(win,'error',None)
        # A part that died while running: once in ten minutes the program starts again by itself.
        if error and time.time()-float(os.environ.get('AXEL_KEYS_CRASHED',0))>600:
            os.environ['AXEL_KEYS_CRASHED']=str(time.time())
            win.again=win.was;error=None
    except Exception as exc:
        en=saved_language()=='en'
        why=diagnose()
        error=why[en] if why else ('Could not open Axel Keys: ' if en else 'Не удалось открыть Axel Keys: ')+type(exc).__name__
    if error:
        dialog=Gtk.MessageDialog(message_type=Gtk.MessageType.ERROR,buttons=Gtk.ButtonsType.CLOSE,text=error)
        dialog.run();dialog.destroy();return 1
    if win.again is not None:
        if app:app.quit()
        lock.close();launcher=str(LAUNCHER)
        os.execv('/usr/bin/python3',['/usr/bin/python3','-I','-B',launcher,*win.again])
    return 0

if __name__=='__main__':raise SystemExit(main())
