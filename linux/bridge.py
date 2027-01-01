#!/usr/bin/python3
"""Explicitly enabled IBus input method for the native Axel Keys engine."""
import json
import os
import re
import select
import shutil
import subprocess
import sys
from subprocess import TimeoutExpired
import time
from pathlib import Path
import gi
gi.require_version('IBus', '1.0')
gi.require_version('Gtk', '3.0')
from gi.repository import IBus, GLib, Gio
from Xlib import X, Xatom, display
sys.path.insert(0, str(Path(__file__).resolve().parent))
from run import BASE, STATE, backend

IBus.init()
from layout import groups
NAME = 'axelkeys-desktop-180'
TEXT = IBus.Text.new_from_string
MOD = IBus.ModifierType
BLOCKED = (MOD.CONTROL_MASK | MOD.MOD1_MASK | MOD.MOD4_MASK | MOD.MOD5_MASK |
           MOD.SUPER_MASK | MOD.HYPER_MASK | MOD.META_MASK | MOD.SHIFT_MASK)
LETTERS = 'a-zA-Zа-яА-ЯёЁіІїЇєЄґҐ'
WORD = re.compile(rf'''(?:^|\s)([«“(\"\[,;]?[{LETTERS}]+(?:[,;’'-][{LETTERS}]+){{0,2}}[.,!?:;…]{{0,3}}[»”)\"]?)\Z''')
CONTEXT = re.compile(rf'(?<!\S)(?:[{LETTERS}]{{1,32}}(?:-[{LETTERS}]{{1,16}})?[ ,.!?;:—-]{{0,3}} ){{1,4}}\Z')
RESULT = re.compile(rf'[{LETTERS}]+(?:[ ’\x27-][{LETTERS}]+){{0,4}}')
OPTIONS = ('typos','layout','mixed_layout','protect_names','names','caps_slip','capitals',
           'split','yo','second_look','doubles','commas','grammar','common_short','phrases',
           'troll','hyphens','ukrainian')
SETTINGS = STATE/'preferences.json'

def shortcut(keyval,state):
    mods=(int(bool(state&MOD.MOD1_MASK))|2*int(bool(state&MOD.CONTROL_MASK))|
          4*int(bool(state&MOD.SHIFT_MASK))|8*int(bool(state&(MOD.MOD4_MASK|MOD.SUPER_MASK))))
    if IBus.KEY_F1<=keyval<=IBus.KEY_F11:return 112+keyval-IBus.KEY_F1,mods
    if mods.bit_count()<2:return None
    key=(IBus.keyval_to_unicode(keyval) or '').upper()
    ru='ЙЦУКЕНГШЩЗФЫВАПРОЛДЯЧСМИТЬ'
    if key and key in ru:key='QWERTYUIOPASDFGHJKLZXCVBNM'[ru.index(key)]
    if len(key)==1 and key.isascii() and key.isalnum():return ord(key),mods
    return None


def preferences():
    defaults = json.loads((BASE/'defaults.json').read_text())
    values = {k:defaults['options'][k] for k in OPTIONS}
    values.update(auto=True, suggest=True, boldness=25, fix_on_enter=True)
    if SETTINGS.is_file():
        try:
            saved = json.loads(SETTINGS.read_text())
            for k,v in values.items():
                if type(saved.get(k)) is type(v) and (k!='boldness' or 0<=saved[k]<=100):
                    values[k] = saved[k]
        except (OSError,ValueError,AttributeError):
            pass
    return values


def config(values):
    return '@%03d'%values['boldness']+''.join(str(int(values[k])) for k in OPTIONS)


class Channel:
    def __init__(self):
        self.options = preferences()
        self.proc = backend()
        self.ready = False
        self.pending = False
        self.data = b''
        self.index_lists({})
        self.audio = None
        self.count = None
        self.pause = None
        self.rules = self.on_word = None
        self.sync_lists=False
        self.forget=False

    def index_lists(self,lists):
        self.lists=lists
        self.sync_lists=True
        self.tab_only={v.casefold() for v in lists.get('tab_only',())}
        self.own={};self.short={};self.blocked=set();self.prefixes=set()
        for word in lists.get('own',()):self.own.setdefault(word.casefold(),word)
        for pattern in lists.get('banned',()):
            if pattern.endswith('*'):self.prefixes.add(pattern[:-1].casefold())
            else:self.blocked.add(pattern.casefold())
        for key,value in lists.get('short',()):
            if len(value)<=512 and not self.banned(value):self.short.setdefault(key.casefold(),value)

    def configure(self,raw,lists):
        import struct
        if lists!=self.lists:self.index_lists(lists)
        self.hotkey=(raw[390],raw[392]) if raw[388] else None
        self.full_screen=bool(raw[400])
        self.spaces=raw[7];self.layout_key=raw[11]
        self.caps_hotkey=(raw[18],raw[20]) if raw[16] else None
        self.options["english_grammar"]=bool(raw[246])
        self.options.update(zip(OPTIONS,map(bool,raw[228:246])))
        self.options.update(boldness=round(struct.unpack_from('f',raw,224)[0]*100),
            delay=round(struct.unpack_from('f',raw,360)[0]),suggest=bool(raw[401]),
            undo_bs=bool(raw[402]),fix_on_enter=bool(raw[403]),confirm=bool(raw[404]),
            paused=bool(raw[412]),accept=raw[418],undo=raw[423],auto=not raw[412])
        Axel.auto,Axel.suggest=self.options['auto'],self.options['suggest']

    def banned(self,word):
        w=word.casefold()
        return w in self.blocked or bool(self.prefixes and any(w[:i] in self.prefixes for i in range(len(w)+1)))

    def receive(self, timeout):
        end = time.monotonic() + timeout
        pipe = self.proc.stdout
        while b'\n' not in self.data:
            if not select.select([pipe], [], [], max(0, end-time.monotonic()))[0]:
                return None
            data = os.read(pipe.fileno(), 4096)
            if not data or len(self.data) + len(data) > 32768:
                self.ready = False
                return None
            self.data += data
        line, self.data = self.data.split(b'\n', 1)
        return line.decode('utf-8', 'replace')

    def request(self,packet):
        if self.pending:
            if self.receive(0) is None:return None
            self.pending=False
        data=memoryview((json.dumps(packet,ensure_ascii=False,separators=(',',':'))+'\n').encode())
        if len(data)>=(1<<20):return None
        # A hard word takes 0.035 s on a free computer and more on a busy one: too short a limit leaves it uncorrected.
        deadline=time.monotonic()+(.3 if 'lists' in packet else .15)
        while data:
            pipe=self.proc.stdin
            if not select.select([], [pipe],[],max(0,deadline-time.monotonic()))[1]:raise TimeoutError
            data=data[os.write(pipe.fileno(),data[:4096]):]
        line=self.receive(max(0,deadline-time.monotonic()))
        self.pending=line is None
        return json.loads(line) if line else None

    def feedback_reset(self):
        self.forget=True
        self.sync_forget()

    def sync_forget(self):
        """A busy engine is no dead one: what is still to be forgotten goes with the next word."""
        if self.ready and getattr(self,'forget',False):
            try:
                if self.request(dict(forget_feedback=True)) is True:self.forget=False
            except (OSError,ValueError):self.ready=False

    def returned(self,typed,offered):
        if not self.ready or not self.rules or not self.rules.feedback:return
        self.sync_forget()
        if getattr(self,'forget',False):return
        pair=[typed.rstrip(),offered.rstrip()]
        if all(2<=len(s)<=34 and s.isalpha() for s in pair):
            try:self.request(dict(returned=pair))
            except (OSError,ValueError):self.ready=False

    def ask(self, context, word, suggest=False, *, start=False, previous=None, explicit=False):
        if not self.ready or self.proc.poll() is not None:
            return None
        if self.options.get('paused') or self.banned(word) or len(word)>34:return None
        if word and not WORD.fullmatch(word):return None
        key=word.casefold()
        if key in self.tab_only and not explicit:return None
        self.sync_forget()
        try:
            if self.sync_lists:
                if self.request(dict(lists=self.lists)) is not True:return None
                self.sync_lists=False
            value=self.request(dict(ctx=context.replace('\r','\n'),word=word,suggest=suggest,
                options=config(self.options),start=start,previous=previous,
                english_grammar=self.options.get("english_grammar",False)))
            if suggest:
                if isinstance(value,str) and value and len(value)<=56 and RESULT.fullmatch(word+value) and not self.banned(word+value):return value
                return None
            if not isinstance(value,list) or len(value)!=4:return None
            back,target,kind,layout=value
            if type(back)!=int or not 0<=back<=min(35,len(context)):return None
            if not isinstance(target,str) or not 0<len(target)<=512 or not target.isprintable() or self.banned(target):return None
            old=(context[-back:] if back else '')+word
            if back:
                # Rust omits the unchanged prefix. For a comma this replaces
                # just a space, sometimes the space before a two-word conjunction.
                cut=len(context)-back
                if cut and not context[cut-1].isspace():
                    if old.startswith(' '):
                        carry=old[1:-len(word)] if word else ''
                        if not (self.options['commas'] and context[cut-1].isalpha()
                                and (not carry or re.fullmatch(rf'[{LETTERS}]{{1,32}} ',carry))
                                and target.startswith(', '+carry) and WORD.fullmatch(target[2+len(carry):])):return None
                    else:
                        # A grammatical ending can change without its stem. Check
                        # the entire previous token and keep it intact for undo.
                        prefix=context[:cut].rsplit(' ',1)[-1]
                        if not re.fullmatch(rf'[{LETTERS}]{{1,32}} ',prefix+context[cut:]):return None
                        if kind not in ('Typo','Grammar','Capital','Yo') or not RESULT.fullmatch(prefix+target.rstrip(',.?!:;…')):return None
                        old=prefix+old;target=prefix+target
                elif not re.fullmatch(rf'[{LETTERS}]{{1,32}} ',context[cut:]):return None
            if any(c in word.rstrip(',.!?;') for c in ',;[') and kind!='Layout':return None
            if old!=target:return old,target,layout
        except (OSError,ValueError):
            self.ready = False
        return None

    def stop(self):
        self.ready = False
        self.proc.stdin.close()
        self.proc.stdout.close()
        try:self.proc.wait(timeout=.3)
        except TimeoutExpired:GLib.timeout_add(200,lambda:self.proc.poll() is None)


# Keys that move the caret or edit text: what is typed next may continue a word that is already there.
NAVIGATION = frozenset((IBus.KEY_BackSpace,IBus.KEY_Delete,IBus.KEY_Left,IBus.KEY_Right,IBus.KEY_Up,
    IBus.KEY_Down,IBus.KEY_Home,IBus.KEY_End,IBus.KEY_Page_Up,IBus.KEY_Page_Down,IBus.KEY_KP_Left,
    IBus.KEY_KP_Right,IBus.KEY_KP_Up,IBus.KEY_KP_Down,IBus.KEY_KP_Home,IBus.KEY_KP_End,
    IBus.KEY_KP_Page_Up,IBus.KEY_KP_Page_Down,IBus.KEY_KP_Delete))
# Keys that alone do nothing to the text: pressing one must not end the composed word.
MODIFIERS = (IBus.KEY_Shift_L,IBus.KEY_Shift_R,IBus.KEY_Caps_Lock,IBus.KEY_Control_L,IBus.KEY_Control_R,
    IBus.KEY_Alt_L,IBus.KEY_Alt_R,IBus.KEY_Super_L,IBus.KEY_Super_R,IBus.KEY_Meta_L,IBus.KEY_Meta_R,
    IBus.KEY_ISO_Level3_Shift)


class Primary:
    """Is the X PRIMARY selection newer than the last typed character?

    Firefox, Chromium and Qt keep owning PRIMARY after the text is deselected. A live selection
    cannot outlast typing: the character replaces or cancels it. So an owner that has not changed
    since the last typed character is left over. Without XFixes every owner counts, as before."""
    def __init__(self,x):
        self.x=x;self.fresh=True;self.watching=False
        try:
            from Xlib.ext import xfixes
            if x.has_extension('XFIXES'):
                x.xfixes_query_version()
                x.xfixes_select_selection_input(x.screen().root,Xatom.PRIMARY,xfixes.XFixesSetSelectionOwnerNotifyMask)
                self.watching=True
        except Exception:pass

    def drain(self):
        """Read what came before the last reply of the server."""
        while self.x.pending_events():
            if getattr(self.x.next_event(),'selection',None)==Xatom.PRIMARY:self.fresh=True

    def live(self):
        if not self.watching:return True
        self.drain();return self.fresh

    def typed(self):
        if not self.watching:return
        self.x.get_selection_owner(Xatom.PRIMARY)  # a round trip: earlier changes arrive before it
        self.drain();self.fresh=False

    def doubt(self):
        self.fresh=True


class Axel(IBus.Engine):
    __gtype_name__ = 'AxelKeysDesktopIBus'
    channel = None
    auto = suggest = True
    timer = last_shift = 0
    proposal = undo = None
    x11 = None
    primary = None

    def watch_primary(self):
        # One watcher for all fields: they share the X connection its events come to.
        if Axel.primary is None or Axel.primary.x is not self.x11:Axel.primary=Primary(self.x11)
        return Axel.primary

    def note_selection(self,keyval,state):
        """After a key: typing ends a selection, a few shortcuts make one."""
        if state&MOD.RELEASE_MASK or not self.focused or self.x11 is None or hasattr(self.x11,'names'):return
        try:
            watch=self.watch_primary()
            chord=state&(BLOCKED&~MOD.SHIFT_MASK)
            if (state&MOD.SHIFT_MASK and keyval in NAVIGATION and keyval not in (IBus.KEY_BackSpace,IBus.KEY_Delete)
                    or chord==MOD.CONTROL_MASK and keyval in (IBus.KEY_a,IBus.KEY_A,IBus.KEY_Cyrillic_ef,IBus.KEY_Cyrillic_EF)):
                watch.doubt()
            elif not chord and (keyval in (IBus.KEY_BackSpace,IBus.KEY_Delete)
                    or (IBus.keyval_to_unicode(keyval) or '\0').isprintable()):
                watch.typed()
        except Exception:
            if Axel.primary:Axel.primary.doubt()

    def selection(self):
        # GTK3 can report identical cursor/anchor even with selected text. A
        # selection in a different process (e.g. Helium) is unrelated. Query
        # ownership only, never the selection contents. Fail closed on X errors.
        if hasattr(self.x11,'names'):return self.x11.selected()
        try:
            x=self.x11
            owner=x.get_selection_owner(Xatom.PRIMARY)
            if owner==X.NONE:return False
            if not self.watch_primary().live():return False
            from Xlib.ext import res
            if not x.has_extension('X-Resource'):return True
            focus=x.get_input_focus().focus
            if not hasattr(focus,'id'):return True
            def pid(window):
                ids=x.res_query_client_ids([dict(client=window.id,mask=res.LocalClientPIDMask)]).ids
                return ids[0].value[0] if len(ids)==1 and len(ids[0].value)==1 else None
            a,b=pid(owner),pid(focus)
            return not (a and b and a!=b)
        except Exception:
            return True
    enabled = focused = False

    def fullscreen(self):
        if getattr(self.channel,'full_screen',True) or hasattr(self.x11,'names'):return False
        try:
            x=self.x11
            if not hasattr(self,'state_atoms'):
                self.state_atoms=[x.intern_atom(k) for k in ('_NET_WM_STATE','_NET_WM_STATE_FULLSCREEN')]
            state,full=self.state_atoms
            win=x.get_input_focus().focus
            root=x.screen().root
            for _ in range(12):
                if win==root:return False
                prop=win.get_property(state,Xatom.ATOM,0,64)
                if prop and full in prop.value:return True
                win=win.query_tree().parent
        except Exception:pass
        return True

    def field(self,allow_paused=False):
        """A plain text field with the keyboard, never a password."""
        purpose, hints = self.get_content_type()
        return (self.enabled and self.focused and self.channel and self.channel.ready and (allow_paused or not self.channel.options.get('paused'))
                and purpose in (IBus.InputPurpose.FREE_FORM, IBus.InputPurpose.ALPHA)
                and not hints & (IBus.InputHints.PRIVATE | IBus.InputHints.NO_SPELLCHECK) and not self.fullscreen())

    def eligible(self,allow_paused=False,sound=False,helium=False):
        return (self.field(allow_paused)
                and self.client_capabilities & (IBus.Capabilite.PREEDIT_TEXT if helium else IBus.Capabilite.SURROUNDING_TEXT)
                and (self.channel.rules.mode(self.x11,helium=helium)==('sound' if sound else 'on') if self.channel.rules else not helium))

    def audible(self):
        """Keys sound where input is on or 'sound only', whether or not the program shows its text."""
        return bool(self.field() and (not self.channel.rules or self.channel.rules.mode(self.x11) in ('on','sound')))

    def arm_tap(self,keyval,state):
        key=(0,IBus.KEY_Control_L,IBus.KEY_Control_R)[getattr(self.channel,'layout_key',0)]
        if key and not state&BLOCKED and keyval==key:self.ctrl_tap=keyval,time.monotonic()

    def reset_context(self):
        self.composition='';self.skip_token=False;self.tail=''
        self.clear_preview()
        self.undo = self.undo_group = None
        self.last_fix=None;self.ctrl_tap=None
        self.rejection=None
        self.last_shift = 0
        IBus.Engine.do_set_surrounding_text(self, TEXT(''), 0, 0)
        if self.eligible():
            self.get_surrounding_text()

    def do_set_surrounding_text(self, text, cursor, anchor):
        if self.eligible():
            IBus.Engine.do_set_surrounding_text(self, text, cursor, anchor)
            if self.proposal and self.input_word(True)!=self.proposal[0]:
                self.clear_preview()
        else:
            self.clear_preview()

    def do_set_content_type(self, purpose, hints):
        self.reset_context()

    def do_set_capabilities(self, caps):
        self.reset_context()

    def do_focus_in(self):
        self.focused = True
        # Another field of the same program may show its old selection again.
        if self.primary:self.primary.doubt()
        self.reset_context()

    def do_focus_out(self):
        self.focused = False
        self.reset_context()

    def do_enable(self):
        self.enabled = True
        self.reset_context()

    def do_disable(self):
        self.enabled = False
        self.reset_context()

    def do_reset(self):
        self.reset_context()

    def current(self):
        if not self.eligible() or self.selection():
            return None
        text, cursor, anchor = self.get_surrounding_text()
        if not text or cursor != anchor:
            return None
        s = text.get_text()
        if not 1 <= cursor <= len(s) or (cursor < len(s) and not s[cursor].isspace()):
            return None
        return s[max(0,cursor-160):cursor], cursor

    def input_word(self, following=False):
        current = self.current()
        if not current:
            return None
        before, pos = current
        if following and before.endswith(' '):
            context = CONTEXT.search(before)
            return (context[0], '', pos) if context else None
        match = WORD.search(before)
        if not match:
            return None
        word = match[1]
        if len(word)>34:return None
        left = before[:-len(word)]
        context = CONTEXT.search(left)
        return context[0] if context else ('\r' if left.endswith('\n') else ''), word, pos

    def clear_preview(self):
        if self.timer:
            GLib.source_remove(self.timer)
            self.timer = 0
        if self.proposal:
            self.proposal = None
            self.hide_auxiliary_text()

    def preview(self, char):
        self.timer = 0
        item = self.input_word(char==' ')
        if item and (item[1] or ' ')[-1].lower() == char.lower():
            context, word, pos = item
            o=self.channel.options
            if word and (o.get('confirm') or word.casefold() in self.channel.tab_only):
                target=self.channel.ask(context,word,start=pos==len(context+word),explicit=True)
                if target:
                    self.proposal=item,target,True
                    self.update_auxiliary_text(TEXT(target[1]+'  ⇥ Tab'),True)
                    return False
            suffix = self.channel.ask(context,word,True) if self.suggest else None
            if suffix:
                self.proposal = item, suffix,False
                self.update_auxiliary_text(TEXT(word+suffix+'  '+('⇥ Tab','→','Alt R')[o.get('accept',0)]), True)
        return False

    def undo_last(self,toggle=True):
        self.last_fix=None
        saved, self.undo = self.undo, None
        current = self.current()
        if not saved or not current:
            return False
        pos, inserted, original, when, suggestion, redo = saved
        if time.monotonic()-when>10 or current[1]!=pos or not current[0].endswith(inserted):
            return False
        if inserted:self.delete_surrounding_text(-len(inserted), len(inserted))
        if original:self.commit_text(TEXT(original))
        if self.channel.count:
            self.channel.count(suggestion,(len(original)-len(inserted)) if redo else (len(inserted)-len(original)),not redo)
        self.rejection=(original,inserted) if not suggestion and not redo and self.channel.rules and self.channel.rules.feedback else None
        switch=getattr(self,'undo_group',None)
        self.undo_group=None
        if switch and switch[0]==saved[3] and self.channel.rules and self.channel.rules.switch_layout:
            restored=groups.change(self.x11,restore=switch[1])
        else:restored=None
        if toggle and original:
            self.undo=pos-len(inserted)+len(original),original,inserted,time.monotonic(),suggestion,not redo
            if restored:self.undo_group=self.undo[3],restored
        return True

    def switch_group(self,layout=None):
        if layout and not (self.channel.rules and self.channel.rules.switch_layout):return None
        return groups.change(self.x11,layout)

    def change_case(self):
        item=self.input_word()
        if not item:return False
        ctx,word,pos=item
        if not word.isalpha():return False
        fixed=word.lower() if word.isupper() else word.upper()
        self.delete_surrounding_text(-len(word),len(word));self.commit_text(TEXT(fixed))
        self.undo=pos,fixed,word,time.monotonic(),False,False
        return True

    composition=''
    skip_token=False
    # What went into a field whose text cannot be read, as far as it is known.
    tail=''

    def compose(self,word):
        self.composition=word
        self.update_preedit_text_with_mode(TEXT(word),len(word),bool(word),IBus.PreeditFocusMode.COMMIT)

    def helium_key(self,keyval,state):
        # No surrounding text: edit only the client's visible IME composition.
        if not self.eligible(helium=True):return False
        word=self.composition
        if keyval in MODIFIERS:return False
        plain=not state & (BLOCKED & ~MOD.SHIFT_MASK)
        char=(IBus.keyval_to_unicode(keyval) or '') if plain else ''
        if plain and keyval==IBus.KEY_BackSpace and word:
            self.compose(word[:-1]);return True
        letter=bool(re.fullmatch('['+LETTERS+']',char))
        punct=bool(word and char and char in '.,!?:;…')
        if not self.skip_token and len(word)<34 and ((letter and len(word)<32 and (not word or word[-1].isalpha() or word[-1] in ',;[') and WORD.fullmatch(word+char)) or (punct and WORD.fullmatch(word+char)) or (not word and char in ('[',',',';'))):
            self.compose(word+char);return True
        space=plain and keyval==IBus.KEY_space
        check=plain and keyval==IBus.KEY_F8
        enter=plain and keyval in (IBus.KEY_Return,IBus.KEY_KP_Enter)
        # The caret moved or a letter of an old word was erased: leave the rest of that word alone.
        # Where the whole field was erased, or what is left of it ends a word, the next one is new.
        if keyval==IBus.KEY_BackSpace and plain:
            if self.tail:
                self.tail=self.tail[:-1];self.skip_token=self.tail[-1:].isalpha()
        elif keyval==IBus.KEY_BackSpace or keyval in (IBus.KEY_a,IBus.KEY_Cyrillic_ef) and state&MOD.CONTROL_MASK:
            self.tail='';self.skip_token=False
        elif keyval in (IBus.KEY_Delete,IBus.KEY_KP_Delete):
            # It takes what is ahead of the caret: whether a word is unfinished stays as it was.
            self.tail=''
        elif keyval in NAVIGATION:
            self.tail='';self.skip_token=True
        else:
            self.skip_token=bool(not space and char and char.isprintable())
            if not word:self.tail=(self.tail+char)[-80:]
        if not word:return False
        o=self.channel.options
        target=None
        if check or ((space or (enter and o['fix_on_enter'])) and self.auto and not o.get('confirm') and not state&MOD.SHIFT_MASK):
            target=self.channel.ask('',word,explicit=check)
        self.compose('')
        written=(target[1] if target else word)+(' ' if space else '')
        self.tail=(self.tail+written)[-80:]
        self.commit_text(TEXT(written))
        if target and target[2]:self.switch_group(target[2])
        if target and self.channel.count:self.channel.count(False,len(target[1])-len(word))
        if (space or enter) and self.channel.on_word:self.channel.on_word()
        return bool(space or check)

    def do_process_key_event(self, keyval, keycode, state):
        handled=self.process_key(keyval,keycode,state)
        if self.client_capabilities & IBus.Capabilite.SURROUNDING_TEXT:self.note_selection(keyval,state)
        return handled

    def process_key(self, keyval, keycode, state):
        tap=getattr(self,'ctrl_tap',None);self.ctrl_tap=None
        limited=not (self.client_capabilities & IBus.Capabilite.SURROUNDING_TEXT)
        if state & MOD.RELEASE_MASK:
            if tap and tap[0]==keyval and time.monotonic()-tap[1]<.28 and self.eligible(helium=limited):
                # The other layout must not go on inside the composed word.
                if limited and self.composition:word=self.composition;self.compose('');self.commit_text(TEXT(word))
                self.switch_group()
            return False
        if self.channel and self.channel.pause and getattr(self.channel,'hotkey',None) and shortcut(keyval,state)==self.channel.hotkey and self.eligible(True,helium=limited):
            if limited and self.composition:
                word=self.composition;self.compose('');self.commit_text(TEXT(word))
            self.clear_preview();self.undo=None
            if time.monotonic()-getattr(self,'last_pause',0)>.35:
                self.last_pause=time.monotonic();self.channel.pause();self.reset_context()
            return True
        if limited:
            if not self.channel:return False
            if (self.channel.audio and not state&(BLOCKED&~MOD.SHIFT_MASK) and (IBus.keyval_to_unicode(keyval)
                    or keyval in (IBus.KEY_BackSpace,IBus.KEY_Return)) and self.audible()):
                self.channel.audio(keyval in (IBus.KEY_space,IBus.KEY_Return))
            self.arm_tap(keyval,state)
            if self.channel.caps_hotkey and shortcut(keyval,state)==self.channel.caps_hotkey and self.eligible(helium=True):
                # Without the text of the program only the word still being composed can be changed.
                word=self.composition
                if not word.isalpha():return False
                self.compose(word.lower() if word.isupper() else word.upper());return True
            return self.helium_key(keyval,state)
        if not self.eligible():
            if self.channel and self.channel.audio and not state&BLOCKED and self.eligible(sound=True) and IBus.keyval_to_unicode(keyval):self.channel.audio(keyval==IBus.KEY_space)
            return False
        proposal = self.proposal
        self.clear_preview()
        self.arm_tap(keyval,state)
        if self.channel.caps_hotkey and shortcut(keyval,state)==self.channel.caps_hotkey:return self.change_case()
        o=self.channel.options
        undo=o.get('undo',0)
        ctrlalt=MOD.CONTROL_MASK|MOD.MOD1_MASK
        if self.undo:
            if keyval in (IBus.KEY_Control_L,IBus.KEY_Control_R,IBus.KEY_Alt_L,IBus.KEY_Alt_R) and undo in (1,2):return False
            if o.get('undo_bs') and keyval==IBus.KEY_BackSpace and not state&BLOCKED and not self.undo[-1]:
                return self.undo_last(False)
            if state&BLOCKED==ctrlalt and ((undo==1 and keyval in (IBus.KEY_z,IBus.KEY_Cyrillic_ya)) or
                (undo==2 and keyval==IBus.KEY_BackSpace)):return self.undo_last()
        if undo==0 and keyval in (IBus.KEY_Shift_L,IBus.KEY_Shift_R) and not state & (BLOCKED & ~MOD.SHIFT_MASK):
            now = time.monotonic()
            if self.undo and now-self.last_shift < .45:
                self.last_shift = 0
                self.undo_last()
            else:
                self.last_shift = now
            return False
        rejected=getattr(self,'rejection',None);self.rejection=None
        if rejected and (IBus.keyval_to_unicode(keyval) or '').isalpha():self.channel.returned(*rejected)
        self.undo = None
        self.last_shift = 0
        if state & (BLOCKED & ~MOD.SHIFT_MASK):
            return False
        if self.channel.audio and (IBus.keyval_to_unicode(keyval) or keyval in (IBus.KEY_BackSpace,IBus.KEY_Return)):
            self.channel.audio(keyval in (IBus.KEY_space,IBus.KEY_Return))
        if self.suggest or o.get('confirm') or self.channel.tab_only:
            char = IBus.keyval_to_unicode(keyval) or ''
            if re.fullmatch('['+LETTERS+']',char) or (char==' ' and not state & MOD.SHIFT_MASK and not self.selection()):
                self.timer = GLib.timeout_add(max(20,o.get('delay',35)),self.preview,char)
        if state & MOD.SHIFT_MASK:
            return False
        space = keyval == IBus.KEY_space and self.auto and not o.get('confirm')
        enter = keyval in (IBus.KEY_Return, IBus.KEY_KP_Enter) and self.auto and o['fix_on_enter'] and not o.get('confirm')
        accept=(IBus.KEY_Tab,IBus.KEY_Right,IBus.KEY_Alt_R)[o.get('accept',0)]
        tab = proposal and keyval==(IBus.KEY_Tab if proposal[2] else accept)
        if space and self.channel.spaces:
            here=self.current()
            if here and re.search(r'[\w»”)] $|[.,:;!?] $',here[0]):
                if self.channel.spaces==2 and here[0][-2].isalpha():
                    self.delete_surrounding_text(-1,1);self.commit_text(TEXT('. '))
                    self.undo=here[1]+1,'. ',' ',time.monotonic(),False,False
                return True
        if not space and not enter and not tab and keyval != IBus.KEY_F8:
            return False
        item = self.input_word(bool(tab))
        if not item:
            return False
        context, word, pos = item
        if (space or enter) and self.channel.on_word:self.channel.on_word()
        if tab and proposal[2]:
            if item!=proposal[0]:return False
            target=proposal[1];space=True
        elif tab:
            if item!=proposal[0]:
                return False
            append = proposal[1]+' '
            self.commit_text(TEXT(append))
            self.undo = pos+len(append), word+append, word, time.monotonic(),True,False
            if self.channel.count:self.channel.count(True,len(append))
            return True
        else:
            previous=None
            last=getattr(self,'last_fix',None);self.last_fix=None
            if last and pos-len(word)==last[0] and context.endswith(last[1]+' '):previous=last[2]
            target=self.channel.ask(context,word,start=pos==len(context+word),previous=previous,explicit=keyval==IBus.KEY_F8)
        if not target:
            return keyval == IBus.KEY_F8
        old,target,layout=target
        if self.input_word()!=item:return False
        end = ' ' if space else ''
        self.delete_surrounding_text(-len(old), len(old))
        self.commit_text(TEXT(target+end))
        if self.channel.count:self.channel.count(False,len(target)-len(old))
        changed=self.switch_group(layout) if layout else None
        if enter:
            return False
        self.undo = pos-len(old)+len(target+end), target+end, old+end, time.monotonic(),False,False
        self.undo_group=(self.undo[3],changed) if changed else None
        if space and target.isalpha() and old.isalpha():self.last_fix=(self.undo[0],target,old)
        return True


class Trouble(RuntimeError):
    """Why input cannot be connected, in both languages; str() follows the language of the system."""
    def __init__(self,ru,en):
        super().__init__(ru);self.ru,self.en=ru,en

    def __str__(self):
        lang=next((os.environ[k] for k in ('LC_ALL','LC_MESSAGES','LANG') if os.environ.get(k)),'ru')
        return self.en if lang.lower().startswith('en') else self.ru


class Session:
    def __init__(self):
        self.bus = IBus.Bus.new()
        self.conn = None
        self.previous = ''
        # GNOME sets its own engine with every change of the layout: take the place back.
        self.taken = []
        self.bus.set_watch_ibus_signal(True)
        self.watch = self.bus.connect('global-engine-changed', self.changed)
        self.on = False

    def changed(self, bus, name):
        now = time.monotonic()
        self.taken = [t for t in self.taken if now - t < 5]
        if self.on and name.startswith('xkb:') and len(self.taken) < 8:
            self.taken.append(now)
            self.previous = name
            self.bus.set_global_engine_async(NAME, 4000, None, None, None)

    def name(self):
        desc = self.bus.get_global_engine() if self.bus.is_connected() else None
        return desc.get_name() if desc else ''

    def start(self):
        """Many desktops install IBus and never start it."""
        daemon = shutil.which('ibus-daemon')
        if not daemon:
            raise Trouble('IBus не установлен. Установите пакет ibus и повторите.',
                          'IBus is not installed. Install the ibus package and try again.')
        stopped = Trouble('IBus не запущен и не запустился. Выполните «ibus-daemon -drx» или войдите в систему заново.',
                          'IBus is not running and did not start. Run "ibus-daemon -drx" or log in again.')
        try:
            subprocess.run([daemon, '-drx'], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                           stderr=subprocess.DEVNULL, timeout=5, check=True)
        except (OSError, subprocess.SubprocessError):
            raise stopped
        end = time.monotonic() + 5
        while not self.bus.is_connected():
            if time.monotonic() > end:
                raise stopped
            # The bus object connects by itself once the daemon has written its address.
            if not GLib.MainContext.default().iteration(False):
                time.sleep(.03)
        self.bus.set_watch_ibus_signal(False)
        self.bus.set_watch_ibus_signal(True)

    def register(self):
        if not self.bus.is_connected():
            self.start()
        self.previous = self.name()
        if not self.previous and self.bus.is_connected():
            # A new IBus (1.5.35) starts with no layout chosen at all.
            self.bus.set_global_engine('xkb:us::eng')
            self.previous = self.name()
        if not self.previous.startswith('xkb:'):
            raise Trouble('Сначала выберите обычную раскладку XKB в IBus (настройки IBus или клавиатуры).',
                          'First choose a plain XKB keyboard layout in IBus (IBus or keyboard settings).')
        self.conn = Gio.DBusConnection.new_for_address_sync(IBus.get_address(),
            Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION,
            None, None)
        self.factory = IBus.Factory.new(self.conn)
        self.factory.add_engine(NAME, Axel.__gtype__)
        obj = IBus.Component.new('org.freedesktop.IBus.AxelKeysDesktop',
            'Axel Keys', '1.9.7', '', '', '', '', '')
        obj.add_engine(IBus.EngineDesc(name=NAME, longname='Axel Keys',
            language='en', layout='default', icon=str(BASE/'axel.png'), symbol='Ax',
            description='Axel Keys · русский и английский'))
        raw = obj.serialize_object()
        value = GLib.Variant.new_from_bytes(raw.get_type(), raw.get_data_as_bytes(), True)
        self.conn.call_sync(IBus.SERVICE_IBUS, IBus.PATH_IBUS, IBus.INTERFACE_IBUS,
            'RegisterComponent', GLib.Variant('(v)', (value,)), None, Gio.DBusCallFlags.NONE, 3000, None)

    def switch(self, name, done):
        def finish(bus, result, data):
            try:
                ok = bus.set_global_engine_async_finish(result)
            except GLib.Error:
                ok = False
            done(bool(ok))
        self.bus.set_global_engine_async(name, 4000, None, finish, None)

    def disconnect(self, done):
        self.on = False
        if not self.conn:
            done()
            return
        keep = self.name()
        if not keep or keep == NAME:
            keep = self.previous
        def detach(*unused):
            if not self.conn.is_closed():
                self.conn.close_sync(None)
            self.conn = None
            GLib.timeout_add(150, verify)
        def verify():
            if self.bus.is_connected() and self.name() in ('', NAME):
                self.bus.set_global_engine(keep)
            done()
            return False
        if self.name() == NAME:
            self.switch(keep, detach)
        else:
            detach()
