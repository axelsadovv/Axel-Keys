//! The picture is painted on a thread of its own. The shell waits for every answer on the thread
//! that also takes the keys from IBus, so no answer may wait for a whole repaint.
use super::*;
use std::{sync::{Arc,Condvar,Mutex},time::Duration};
/// How long an answer waits: enough for a hover, too short to be felt while typing.
const SOON:Duration=Duration::from_millis(6);
/// The newest scene that is still to be painted; an older one that waits is dropped.
struct Work {frame:gfx::Frame,scene:paint::Scene,mouse:[f32;2],time:f64,size:(usize,usize)}
#[derive(Default)]
struct State {
    work:Option<Work>,
    atlas:Option<Vec<u8>>,
    photo:Option<(usize,usize,Vec<u8>)>,
    /// The last finished picture, until it is shown.
    ready:Vec<u32>,
    /// The size of `ready`.
    size:(usize,usize),
    /// The processor cannot keep up with the background.
    slow:bool,
    fresh:bool,
    busy:bool,
    level:u8,
}
type Shelf=Arc<(Mutex<State>,Condvar)>;
pub(super) struct Easel {shelf:Shelf,picture:&'static mut [u32],first:bool,
    /// Pixels to a point, the size to be drawn and the size of what the shell sees now.
    scale:f32,size:(usize,usize),pub(super) shown:(usize,usize),photo:bool}
/// The picture for a scale: never larger than the shared memory.
pub(super) fn pixels(scale:f32)->(usize,usize) {
    (((W as f32*scale).round() as usize).clamp(1,MAX_W),((H as f32*scale).round() as usize).clamp(1,MAX_H))
}
fn painter(shelf:Shelf) {
    let (state,bell)=&*shelf;
    let mut paint=paint::Paint::new(W,H,1.);
    let mut buffer=vec![0u32;W*H];
    let mut atlas=Vec::new();
    loop {
        let (work,letters,photo)={
            let mut s=lock(state);
            while s.work.is_none() {s=bell.wait(s).unwrap_or_else(|e|e.into_inner());}
            s.busy=true;
            (s.work.take(),s.atlas.take(),s.photo.take())
        };
        let Some(w)=work else {continue};
        if let Some(a)=letters {atlas=a;}
        if let Some((pw,ph,data))=photo {paint.set_photo(pw,ph,&data);}
        let (width,height)=w.size;
        if !paint.is_for(width,height,w.scene.scale) {
            paint=paint.resized(width,height,w.scene.scale);
            buffer=vec![0;width*height];
        }
        let drawn=paint.draw(&w.frame,&atlas,&w.scene,w.mouse,w.time,&mut buffer);
        let level=paint.level(&w.scene);
        let mut s=lock(state);
        if drawn {s.ready.clear();s.ready.extend_from_slice(&buffer);s.size=w.size;s.fresh=true;}
        (s.busy,s.level,s.slow)=(false,level,paint.slow());
        bell.notify_all();
    }
}
impl Easel {
    pub(super) fn new(picture:&'static mut [u32])->io::Result<Self> {
        let shelf=Shelf::default();
        lock(&shelf.0).ready=vec![0;W*H];
        let theirs=shelf.clone();
        std::thread::Builder::new().name("easel".into()).spawn(move||painter(theirs))?;
        Ok(Easel{shelf,picture,first:true,scale:1.,size:(W,H),shown:(W,H),photo:false})
    }
    pub(super) fn resize(&mut self,scale:f32) {
        (self.scale,self.size,self.first)=(scale,pixels(scale),true);
    }
    pub(super) fn has_photo(&self)->bool {self.photo}
    pub(super) fn photo(&mut self,w:usize,h:usize,data:Vec<u8>) {
        self.photo=w>0 && h>0 && !data.is_empty();
        lock(&self.shelf.0).photo=Some((w,h,data));
    }
    /// 1: the picture is as it was, 2: it has changed, 3: a newer one is still being painted,
    /// 4: it has changed and a newer one is still being painted.
    pub(super) fn draw(&mut self,ui:&mut Ui,s:&Settings,mouse:[f32;2])->u32 {
        let scene=paint::Scene {
            skin:s.skin,eco:s.eco,
            kind:match s.background.as_str() {"builtin:flat"=>1,"builtin:gradient"=>2,"own"=>3,_=>0},
            frozen:s.graphics_mid || window::LIGHTENED.load(Relaxed),dim:s.bg_dim,blur:s.bg_blur,
            tones:if s.background=="own" {None} else {backdrop::tones(s.bg_base,s.bg_silk)},
            light:ui.light,scale:self.scale,
        };
        let mouse=mouse.map(|v|v*self.scale);
        let frame=gfx::Frame{quads:ui.last.quads.clone(),snaps:ui.last.snaps.clone()};
        let (state,bell)=&*self.shelf;
        let mut shelf=lock(state);
        // The painter may not have taken the last letters yet: newer ones replace them.
        if ui.g.dirty || self.first {shelf.atlas=Some(ui.g.atlas.clone());}
        shelf.work=Some(Work{frame,scene,mouse,time:ui.silk,size:self.size});
        bell.notify_all();
        // The very first picture is waited for: the window opens with it.
        let most=if self.first {Duration::from_secs(5)} else {SOON};
        self.first=false;
        let (mut shelf,_)=bell.wait_timeout_while(shelf,most,|s|s.work.is_some() || s.busy).unwrap_or_else(|e|e.into_inner());
        ui.g.level=shelf.level;
        window::LIGHTENED.store(s.auto_light && (shelf.slow || window::lightened()),Relaxed);
        if shelf.fresh && shelf.size==self.size {
            self.picture[..shelf.ready.len()].copy_from_slice(&shelf.ready);
            self.shown=shelf.size;
            shelf.fresh=false;
            if shelf.work.is_some() || shelf.busy {4} else {2}
        } else if shelf.work.is_some() || shelf.busy {3} else {1}
    }
}
