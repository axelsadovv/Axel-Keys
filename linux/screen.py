"""Private connection to the 1.8 UI, with strictly bounded messages."""
import json, os, math, mmap, time, select, struct, subprocess as sp, tempfile
from run import BASE, STATE, command

CONFIG=STATE/'desktop.json'
LISTS=('own','banned','short','tab_only')
def validate(raw,lists):
    if len(raw)!=432:raise ValueError('settings')
    for pos,limit in [(184,2),(185,8),(388,1),(391,0),(392,15),(418,2),(419,2),(420,2),(423,3),(425,10)]:
        if raw[pos]>limit:raise ValueError('enum')
    for pos in [*range(228,247),*range(400,405),*range(407,413)]:
        if raw[pos]>1:raise ValueError('bool')
    for pos,low,high in [(224,0,1),(360,0,3000),(364,0,1),(368,.1,3),(372,0,2),(376,0,1)]:
        if not low<=struct.unpack_from('f',raw,pos)[0]<=high:raise ValueError('float')
    for i,name in enumerate(LISTS):
        rows=lists[name]
        if type(rows)!=list or len(rows)>4096:raise ValueError('list')
        for row in rows:
            if i==2 and (type(row)!=list or len(row)!=2):raise ValueError('pair')
            for s in (row if i==2 else [row]):
                if type(s)!=str or not 0<len(s.encode())<=4096 or not s.isprintable():raise ValueError('text')

W,H=1080,740
# The largest picture: a screen at 300 %. The same in gui/src/ipc.rs.
MAX_W,MAX_H=3240,2220
LOOK_MOST=256<<10
# The person's own training text, at most 5000 characters.
CUSTOM_MOST=40000
def training_text(value):
    ok=type(value)==str and len(value)<=5000 and '\0' not in value
    try:return value if ok and len(value.encode())<CUSTOM_MOST else ''
    except UnicodeError:return ''
def looks(value):
    # Glass, shapes, movement and the person's own looks. The window reads every number with care;
    # here only the size counts.
    data=json.dumps(value if type(value)==dict else {},ensure_ascii=False).encode()
    return data if len(data)<=LOOK_MOST else b'{}'

def pack(raw,lists,look=None,custom=''):
    validate(raw,lists)
    parts=[raw]
    for i,name in enumerate(LISTS):
        rows=lists[name];parts.append(struct.pack('I',len(rows)))
        for row in rows:
            for s in (row if i==2 else [row]):
                data=s.encode();parts.extend([struct.pack('I',len(data)),data])
    look=looks(look);custom=training_text(custom).encode()
    return b''.join([*parts,struct.pack('I',len(look)),look,struct.pack('I',len(custom)),custom])

def save(path,raw,lists,look=None,custom=''):
    validate(raw,lists)
    with tempfile.NamedTemporaryFile(mode='w',dir=path.parent,delete=False) as f:
        json.dump(dict(version=4,scalars=raw.hex(),lists=lists,look=look or {},custom=training_text(custom)),f,ensure_ascii=False,indent=2)
    os.replace(f.name,path)

class Screen:
    def __init__(self,path=CONFIG,trace=False):
        args=command(True)+['--cards'];data=None;self.card=None
        self.look={};self.file=None;self.painted=0;self.picture=None;self.whole=False;fds=()
        self.custom='';self.size=(W,H)
        # What the window wants next: None for nothing, and whether only the background moves.
        self.wake=0;self.only=False;self.hand=False;self.dirty=True
        if path and path.is_file():
            config=json.loads(path.read_text());raw=bytearray.fromhex(config['scalars'])
            if 'version' not in config:raw[388:393]=b'\x01\x00J\x00\x03'
            # Up to 1.9.1 the economy mode was on from the start and hid the whole look.
            if config.get('version',0)<4:raw[407]=0
            self.look=config.get('look') or {}
            self.custom=training_text(config.get('custom',''))
            data=pack(bytes(raw),config['lists'],self.look,self.custom)
            args+=['config']
        if os.environ.get('AXEL_RENDERER')!='cairo':
            # The window draws itself into memory that both processes see.
            try:
                # Pages are taken only as they are painted: a small window costs no more than before.
                fd=os.memfd_create('axel-picture');os.ftruncate(fd,MAX_W*MAX_H*4)
                self.picture=mmap.mmap(fd,MAX_W*MAX_H*4);fds=(fd,);args.append('--picture=%d'%fd)
            except (AttributeError,OSError):self.picture=None
        self.p=sp.Popen(args,stdin=sp.PIPE,stdout=sp.PIPE,stderr=None if trace else sp.DEVNULL,bufsize=0,pass_fds=fds)
        for fd in fds:os.close(fd)
        self.pending=bytearray();self.path=path;self.state=None
        self.deadline=time.monotonic()+6
        if data:self.send(data)
        self.drill_path=path.with_name('drill.json') if path else None
        self.drill=None;self.paste=None
        if self.drill_path and self.drill_path.is_file():
            if self.drill_path.stat().st_size>16777216:raise ValueError('drill size')
            blob=self.drill_path.read_bytes();self.drill=json.loads(blob)
            if type(self.drill)!=dict:raise ValueError('drill')
            self.send(b'0 0 0 0 -1001\n'+struct.pack('<I',len(blob))+blob)

    def send(self,data):
        view=memoryview(data)
        while view:
            if not select.select([], [self.p.stdin],[],max(0,self.deadline-time.monotonic()))[1]:raise TimeoutError
            view=view[os.write(self.p.stdin.fileno(),view[:4096]):]

    def read(self,n):
        while len(self.pending)<n:
            if not select.select([self.p.stdout],[],[],max(0,self.deadline-time.monotonic()))[0]:raise TimeoutError
            b=os.read(self.p.stdout.fileno(),65536)
            if not b:raise EOFError('Axel Keys: '+str(self.p.poll()))
            self.pending.extend(b)
        result=bytes(self.pending[:n]);del self.pending[:n];return result

    def size_of(self,maximum):
        n=struct.unpack('I',self.read(4))[0]
        if n>maximum:raise ValueError('length')
        return n

    def counters(self,day,values):
        self.deadline=time.monotonic()+1;self.dirty=True
        self.send(b'0 0 0 0 -1003\n'+struct.pack('<6I',day,*values,*([0] if len(values)==4 else [])))

    def notify(self,code,x=0,y=0,button=0,scroll=0):
        if code not in (-1004,-1005,-1006,-1009,-1011):raise ValueError('notification')
        # A new scale: the next picture is painted whole and waited for, as the first one is.
        if code==-1011:self.whole=True
        self.deadline=time.monotonic()+1;self.dirty=True
        self.send(('%d %d %d %d %d\n'%(x,y,button,scroll,code)).encode())

    def photo(self,w,h,data):
        """The background picture for the window, or nothing with 0, 0."""
        self.deadline=time.monotonic()+3;self.dirty=True
        self.send(b'0 0 0 0 -1007\n'+struct.pack('<III',w,h,len(data))+data)

    def host(self,state):
        """What the window says about the system, see gui/src/host.rs."""
        data=json.dumps(state,ensure_ascii=False).encode('utf-8','replace')
        if len(data)>1<<16:raise ValueError('host')
        self.deadline=time.monotonic()+1;self.dirty=True
        self.send(b'0 0 0 0 -1010\n'+struct.pack('<I',len(data))+data)

    def paced(self):
        wake,only,hand,w,h=struct.unpack('<5I',self.read(20))
        if not (0<w<=MAX_W and 0<h<=MAX_H):raise ValueError('picture size')
        self.wake=None if wake==0xffffffff else wake
        self.only,self.hand,self.size=bool(only),bool(hand),(w,h)

    def tick(self):
        """Only the background has moved: no page is built and nothing but the picture changes."""
        self.deadline=time.monotonic()+1
        self.send(b'0 0 0 0 -1012\n');self.painted=self.size_of(4);self.paced()

    def look_file(self,data):
        self.deadline=time.monotonic()+1;self.dirty=True
        self.send(b'0 0 0 0 -1008\n'+struct.pack('<I',len(data))+data)

    def frame(self,x=0,y=0,held=0,scroll=0,key=0):
        # Longer than the painter waits for a whole picture.
        self.deadline=time.monotonic()+(1 if self.state and not self.whole else 6);self.whole=False
        self.send(('%d %d %d %d %d\n'%(x,y,held,scroll,key)).encode())
        n=self.size_of(0xffffffff)
        if n==0xfffffffe:
            if self.size_of(1200*630*4)!=1200*630*4:raise ValueError('card')
            self.card=self.read(1200*630*4);n=self.size_of(0xffffffff)
        if n==0xffffffff:
            value=self.paste() if self.paste else ''
            data=(value or '').replace('\0','')[:10000].encode()
            self.deadline=time.monotonic()+3
            self.send(struct.pack('<I',len(data))+data);n=self.size_of(0xffffffff)
        if n==0xfffffffd:
            name=self.read(self.size_of(4096)).decode();self.file=(name,self.read(self.size_of(65536)));n=self.size_of(30000)
        if n>30000:raise ValueError('frame size')
        dirty=self.size_of(1);t,l=struct.unpack('ff',self.read(8));self.painted=self.size_of(4);self.paced()
        if not n or not all(map(math.isfinite,(t,l))):raise ValueError('frame')
        raw=self.read(432);self.preview=bool(raw[0]);self.capturing=bool(raw[1]);self.action=raw[84]
        self.practice=bool(raw[85]);self.predictions=raw[86]
        raw=b'\0\0'+raw[2:84]+bytes(3)+raw[87:]
        lists={}
        for i,name in enumerate(LISTS):
            rows=lists[name]=[]
            for j in range(self.size_of(4096)):
                row=[self.read(self.size_of(4096)).decode() for k in range(1+(i==2))]
                rows.append(row if i==2 else row[0])
        size=self.size_of(LOOK_MOST);fresh=False
        if size:
            look=json.loads(self.read(size))
            if type(look)!=dict:raise ValueError('look')
            fresh=look!=self.look;self.look=look
        size=self.size_of(16777216)
        if size:
            blob=self.read(size);item=json.loads(blob)
            if type(item)!=dict:raise ValueError('drill')
            if self.drill_path and item!=self.drill:
                with tempfile.NamedTemporaryFile(dir=self.drill_path.parent,delete=False) as f:f.write(blob)
                os.replace(f.name,self.drill_path)
            self.drill=item
        size=self.size_of(CUSTOM_MOST);custom=self.custom
        if size:custom=self.read(size)[1:].decode()
        data=self.read(n*96);atlas=self.read(1024**2) if dirty else None
        self.dirty=False
        state=(raw,lists)
        self.changed=state!=self.state
        fresh|=custom!=self.custom;self.custom=custom
        if self.changed or fresh:
            validate(*state)
            if self.state and self.path:save(self.path,*state,self.look,self.custom)
            self.state=state
        return data,atlas,t,l,x,y,raw[407]

    def close(self):
        self.p.stdin.close();self.p.stdout.close()
        try:self.p.wait(.35)
        except sp.TimeoutExpired:self.p.terminate();self.p.wait(1)
