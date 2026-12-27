//! What a screen reader finds. After each pass the record is copied into a [`Tree`] of plain nodes, and
//! the focus and scrolling are kept up to date in it between passes. UI Automation asks on threads of
//! its own and is answered from that copy at once, however busy the program is. What it wants done goes to the window as a message.
use crate::record::*;
use crate::state::{Choose, State};
use smooth_shapes::Rect;
use std::sync::{Arc, Mutex, MutexGuard};
use windows::core::*;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// A spot, in pixels of the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: Id,
    /// `None`: right under the window.
    pub parent: Option<Id>,
    pub area: Rect,
    pub hidden: bool,
    pub name: String,
    pub role: Role,
    pub value: Option<String>,
    pub range: Option<Range>,
    pub on: Option<bool>,
    pub opens: Option<bool>,
    pub enabled: bool,
    pub can_act: bool,
    pub focusable: bool,
    pub secret: bool,
    /// Choosing it is something else than pressing it, and several can be chosen.
    pub picks: bool,
    /// Its place in a list, counted from 1, and how long the list is.
    pub place: Option<(usize, usize)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tree {
    pub name: String,
    pub nodes: Vec<Node>,
    pub focus: Option<Id>,
}

/// What a screen reader wants done.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Press(Id),
    Focus(Id),
    Choose(Id, Choose),
    Slide(Id, f32),
    Write(Id, String),
    Show(Id),
}

impl Tree {
    pub fn new<A>(name: &str, rec: &Record<A>, st: &State, scale: f32) -> Tree {
        let node = |s: &Spot<A>| Node {
            id: s.id,
            // Only what is on the record can be a parent.
            parent: s.group.or(s.within).filter(|p| rec.spot(*p).is_some()),
            area: rec.place(s, st).scale(scale),
            hidden: rec.seen(s, st).is_none(),
            name: s.name.clone(),
            role: s.role,
            value: s.value.clone(),
            range: s.range,
            on: s.on,
            opens: s.opens,
            enabled: !s.disabled,
            can_act: s.can_act(),
            focusable: s.can_act() && s.frame.is_none() && s.role != Role::List,
            secret: s.secret,
            picks: rec.is_eager(s),
            place: s.group.and_then(|g| rec.group(g)).map(|g| (s.index + 1, g.count)),
        };
        Tree { name: name.into(), nodes: rec.spots.iter().map(node).collect(), focus: Self::focus_in(rec, st) }
    }
    fn focus_in<A>(rec: &Record<A>, st: &State) -> Option<Id> {
        st.focus().filter(|f| rec.spot(*f).is_some())
    }
    /// Take in what an input changes without a new pass: the focus, and where scrolled things are. `rec` is still the one this tree was
    /// made from. It comes with every move of the pointer, so nothing is copied. Returns what has the focus now, if that is new.
    fn follow<A>(&mut self, rec: &Record<A>, st: &State, scale: f32) -> Option<Id> {
        for (n, s) in self.nodes.iter_mut().zip(&rec.spots).filter(|(_, s)| s.strip.is_some()) {
            n.area = rec.place(s, st).scale(scale);
            n.hidden = rec.seen(s, st).is_none();
        }
        let old = std::mem::replace(&mut self.focus, Self::focus_in(rec, st));
        self.focus.filter(|_| self.focus != old)
    }
    fn node(&self, id: Id) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }
    /// The neighbour in a direction; `Some(None)` is the window.
    pub fn next(&self, from: Option<Id>, to: NavigateDirection) -> Option<Option<Id>> {
        let mut kids = self.nodes.iter().filter(|n| n.parent == from);
        #[allow(non_upper_case_globals)]
        match to {
            NavigateDirection_FirstChild => return kids.next().map(|n| Some(n.id)),
            NavigateDirection_LastChild => return kids.next_back().map(|n| Some(n.id)),
            _ => {}
        }
        let me = self.node(from?)?;
        let beside: Vec<Id> = self.nodes.iter().filter(|n| n.parent == me.parent).map(|n| n.id).collect();
        let i = beside.iter().position(|id| *id == me.id)?;
        #[allow(non_upper_case_globals)]
        match to {
            NavigateDirection_Parent => Some(me.parent),
            NavigateDirection_NextSibling => beside.get(i + 1).map(|id| Some(*id)),
            NavigateDirection_PreviousSibling => beside.get(i.checked_sub(1)?).map(|id| Some(*id)),
            _ => None,
        }
    }
    /// What is at a point of the window, in pixels.
    pub fn at(&self, x: f32, y: f32) -> Option<Id> {
        self.nodes.iter().rev().find(|n| !n.hidden && n.area.contains(x, y)).map(|n| n.id)
    }
}

/// Shared by the window and everything handed to screen readers.
pub struct Shared {
    window: isize,
    /// The message that says there is something in `asks`.
    message: u32,
    tree: Mutex<Tree>,
    asks: Mutex<Vec<Ask>>,
}
impl Shared {
    pub fn new(window: HWND, message: u32) -> Arc<Shared> {
        Arc::new(Shared { window: window.0 as isize, message, tree: Default::default(), asks: Default::default() })
    }
    fn tree(&self) -> MutexGuard<'_, Tree> {
        self.tree.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn hwnd(&self) -> Option<HWND> {
        (self.window != 0).then_some(HWND(self.window as _))
    }
    pub fn asks(&self) -> Vec<Ask> {
        std::mem::take(&mut *self.asks.lock().unwrap_or_else(|e| e.into_inner()))
    }
    fn ask(&self, a: Ask) -> Result<()> {
        self.asks.lock().unwrap_or_else(|e| e.into_inner()).push(a);
        match self.hwnd() {
            Some(w) => unsafe { PostMessageW(Some(w), self.message, WPARAM(0), LPARAM(0)) },
            None => Ok(()),
        }
    }
    pub fn root(self: &Arc<Self>) -> IRawElementProviderSimple {
        Element { all: self.clone(), id: None }.into()
    }
    fn element(self: &Arc<Self>, id: Option<Id>) -> IRawElementProviderFragment {
        Element { all: self.clone(), id }.into()
    }
    /// Take in what a pass has left, and tell those who listen what is different.
    pub fn publish(self: &Arc<Self>, new: Tree) {
        let old = std::mem::replace(&mut *self.tree(), new.clone());
        if old == new || !unsafe { UiaClientsAreListening() }.as_bool() {
            return;
        }
        let news = changes(&old, &new);
        for n in news {
            // Whoever listens may be gone already; that is nobody's problem.
            let _ = self.tell(n);
        }
    }
    /// The same for an input after which nothing is painted. See [`Tree::follow`].
    pub fn follow<A>(self: &Arc<Self>, rec: &Record<A>, st: &State, scale: f32) {
        // The lock must be free again before anybody is told, because they ask at once.
        let focus = self.tree().follow(rec, st, scale);
        if let Some(id) = focus.filter(|_| unsafe { UiaClientsAreListening() }.as_bool()) {
            let _ = self.tell(News::Focus(id));
        }
    }
    fn tell(self: &Arc<Self>, n: News) -> Result<()> {
        let of = |id: Option<Id>| self.element(id).cast::<IRawElementProviderSimple>();
        let was = VARIANT::default();
        unsafe {
            match n {
                News::Shape => UiaRaiseStructureChangedEvent(&of(None)?, StructureChangeType_ChildrenInvalidated, [UiaAppendRuntimeId as i32, 0].as_mut_ptr(), 2),
                News::Focus(id) => UiaRaiseAutomationEvent(&of(Some(id))?, UIA_AutomationFocusChangedEventId),
                News::Note(id) => UiaRaiseAutomationEvent(&of(Some(id))?, UIA_LiveRegionChangedEventId),
                News::Name(id, s) => UiaRaiseAutomationPropertyChangedEvent(&of(Some(id))?, UIA_NamePropertyId, &was, &VARIANT::from(s.as_str())),
                News::Value(id, s) => UiaRaiseAutomationPropertyChangedEvent(&of(Some(id))?, UIA_ValueValuePropertyId, &was, &VARIANT::from(s.as_str())),
                News::Level(id, v) => UiaRaiseAutomationPropertyChangedEvent(&of(Some(id))?, UIA_RangeValueValuePropertyId, &was, &VARIANT::from(v as f64)),
                News::On(id, true) => UiaRaiseAutomationEvent(&of(Some(id))?, UIA_SelectionItem_ElementSelectedEventId),
                News::On(..) => Ok(()),
                News::Toggle(id, on) => UiaRaiseAutomationPropertyChangedEvent(&of(Some(id))?, UIA_ToggleToggleStatePropertyId, &was, &VARIANT::from(on as i32)),
                News::Open(id, open) => UiaRaiseAutomationPropertyChangedEvent(&of(Some(id))?, UIA_ExpandCollapseExpandCollapseStatePropertyId, &was, &VARIANT::from(expanded(open).0)),
            }
        }
    }
    /// The window is going away.
    pub fn close(self: &Arc<Self>) {
        *self.tree() = Tree::default();
        unsafe {
            let _ = UiaDisconnectProvider(&self.root());
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Shape,
    Focus(Id),
    Note(Id),
    Name(Id, String),
    Value(Id, String),
    Level(Id, f32),
    On(Id, bool),
    Toggle(Id, bool),
    Open(Id, bool),
}

/// What is worth telling. Places change with every scroll and are not.
pub fn changes(old: &Tree, new: &Tree) -> Vec<News> {
    let mut out = vec![];
    if !old.nodes.iter().map(|n| (n.id, n.parent)).eq(new.nodes.iter().map(|n| (n.id, n.parent))) {
        out.push(News::Shape);
    }
    for n in &new.nodes {
        let Some(o) = old.node(n.id) else {
            if n.role == Role::Note {
                out.push(News::Note(n.id));
            }
            continue;
        };
        if o.name != n.name {
            out.push(News::Name(n.id, n.name.clone()));
        }
        if o.value != n.value && matches!(n.role, Role::Field) && !n.secret {
            out.push(News::Value(n.id, n.value.clone().unwrap_or_default()));
        }
        if let (true, Some(r)) = (o.range != n.range, n.range) {
            out.push(News::Level(n.id, r.value));
        }
        if let (true, Some(on)) = (o.on != n.on, n.on) {
            out.push(if matches!(n.role, Role::Switch | Role::MenuLine) { News::Toggle(n.id, on) } else { News::On(n.id, on) });
        }
        if let (true, Some(open)) = (o.opens != n.opens, n.opens) {
            out.push(News::Open(n.id, open));
        }
    }
    if let Some(f) = new.focus.filter(|_| old.focus != new.focus) {
        out.push(News::Focus(f));
    }
    out
}

fn expanded(open: bool) -> ExpandCollapseState {
    if open {
        ExpandCollapseState_Expanded
    } else {
        ExpandCollapseState_Collapsed
    }
}
fn kind(r: Role) -> UIA_CONTROLTYPE_ID {
    match r {
        Role::Text | Role::Heading | Role::Note => UIA_TextControlTypeId,
        Role::Picture => UIA_ImageControlTypeId,
        Role::Button => UIA_ButtonControlTypeId,
        // Windows has no type for a switch; its own are buttons that can be toggled.
        Role::Switch => UIA_ButtonControlTypeId,
        Role::Slider => UIA_SliderControlTypeId,
        Role::Choice => UIA_GroupControlTypeId,
        Role::Option => UIA_RadioButtonControlTypeId,
        Role::Field => UIA_EditControlTypeId,
        Role::List => UIA_ListControlTypeId,
        Role::Row => UIA_ListItemControlTypeId,
        Role::Menu => UIA_MenuControlTypeId,
        Role::MenuLine => UIA_MenuItemControlTypeId,
        Role::Progress => UIA_ProgressBarControlTypeId,
    }
}

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot,
    IInvokeProvider,
    IToggleProvider,
    IExpandCollapseProvider,
    IRangeValueProvider,
    IValueProvider,
    ISelectionItemProvider,
    IScrollItemProvider
)]
struct Element {
    all: Arc<Shared>,
    id: Option<Id>,
}

/// S_OK with nothing: there is no such thing.
fn none<T>() -> Result<T> {
    Err(Error::empty())
}
fn gone() -> Error {
    Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32))
}

impl Element {
    fn node(&self) -> Result<Node> {
        self.id.and_then(|id| self.all.tree().node(id).cloned()).ok_or_else(gone)
    }
    fn act(&self, ask: impl FnOnce(Id) -> Ask) -> Result<()> {
        let n = self.node()?;
        if !n.enabled {
            return Err(Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTENABLED as i32)));
        }
        self.all.ask(ask(n.id))
    }
    fn change(&self, how: Choose) -> Result<()> {
        if self.node()?.picks {
            self.act(|id| Ask::Choose(id, how))
        } else {
            Err(Error::from_hresult(HRESULT(UIA_E_INVALIDOPERATION as i32)))
        }
    }
    fn range(&self) -> Result<Range> {
        self.node()?.range.ok_or_else(gone)
    }
}

impl IRawElementProviderSimple_Impl for Element_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }
    #[allow(non_upper_case_globals)]
    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        let Ok(n) = self.node() else { return none() };
        let fits = match pattern {
            UIA_InvokePatternId => n.can_act && matches!(n.role, Role::Button | Role::MenuLine | Role::Row),
            UIA_TogglePatternId => n.role == Role::Switch || (n.role == Role::MenuLine && n.on.is_some()),
            UIA_ExpandCollapsePatternId => n.opens.is_some(),
            UIA_RangeValuePatternId => n.range.is_some(),
            UIA_ValuePatternId => n.role == Role::Field,
            UIA_SelectionItemPatternId => n.role == Role::Option || (n.role == Role::Row && n.on.is_some()),
            UIA_ScrollItemPatternId => n.role == Role::Row,
            _ => false,
        };
        if fits {
            Ok(self.to_interface::<IRawElementProviderSimple>().cast()?)
        } else {
            none()
        }
    }
    #[allow(non_upper_case_globals)]
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let nothing = Ok(VARIANT::default());
        let Some(me) = self.id else {
            return match id {
                UIA_NamePropertyId => Ok(VARIANT::from(self.all.tree().name.as_str())),
                UIA_ControlTypePropertyId => Ok(VARIANT::from(UIA_WindowControlTypeId.0)),
                UIA_IsKeyboardFocusablePropertyId => Ok(VARIANT::from(true)),
                _ => nothing,
            };
        };
        let n = self.node()?;
        let words = |s: &str| Ok(VARIANT::from(s));
        match id {
            UIA_NamePropertyId => words(&n.name),
            UIA_ControlTypePropertyId => Ok(VARIANT::from(kind(n.role).0)),
            UIA_AutomationIdPropertyId => words(&format!("{:016x}", me.0)),
            // The second line of a row, the keys of a menu line.
            UIA_FullDescriptionPropertyId if n.role != Role::Field => n.value.as_deref().map_or(nothing, words),
            UIA_IsEnabledPropertyId => Ok(VARIANT::from(n.enabled)),
            UIA_IsKeyboardFocusablePropertyId => Ok(VARIANT::from(n.focusable)),
            UIA_HasKeyboardFocusPropertyId => Ok(VARIANT::from(self.all.tree().focus == Some(me))),
            UIA_IsOffscreenPropertyId => Ok(VARIANT::from(n.hidden)),
            UIA_IsPasswordPropertyId => Ok(VARIANT::from(n.secret)),
            UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => Ok(VARIANT::from(true)),
            UIA_HeadingLevelPropertyId if n.role == Role::Heading => Ok(VARIANT::from(HeadingLevel2.0)),
            UIA_LiveSettingPropertyId if n.role == Role::Note => Ok(VARIANT::from(Polite.0)),
            UIA_PositionInSetPropertyId => n.place.map_or(nothing, |p| Ok(VARIANT::from(p.0 as i32))),
            UIA_SizeOfSetPropertyId => n.place.map_or(nothing, |p| Ok(VARIANT::from(p.1 as i32))),
            _ => nothing,
        }
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        match (self.id, self.all.hwnd()) {
            (None, Some(w)) => unsafe { UiaHostProviderFromHwnd(w) },
            _ => none(),
        }
    }
}

impl IRawElementProviderFragment_Impl for Element_Impl {
    fn Navigate(&self, to: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let next = self.all.tree().next(self.id, to);
        next.map_or_else(none, |id| Ok(self.all.element(id)))
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        // The window's own comes from its handle.
        let Some(id) = self.id else { return Ok(std::ptr::null_mut()) };
        unsafe {
            let a = SafeArrayCreateVector(VT_I4, 0, 3);
            for (i, v) in [UiaAppendRuntimeId as i32, id.0 as i32, (id.0 >> 32) as i32].iter().enumerate() {
                SafeArrayPutElement(a, &(i as i32), v as *const i32 as _)?;
            }
            Ok(a)
        }
    }
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        // The window's own is known to Windows.
        if self.id.is_none() {
            return Ok(UiaRect::default());
        }
        let r = self.node()?.area;
        let mut p = POINT::default();
        if let Some(w) = self.all.hwnd() {
            unsafe {
                let _ = ClientToScreen(w, &mut p);
            }
        }
        Ok(UiaRect { left: (r.x + p.x as f32) as f64, top: (r.y + p.y as f32) as f64, width: r.w as f64, height: r.h as f64 })
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }
    fn SetFocus(&self) -> Result<()> {
        if self.id.is_none() {
            Ok(())
        } else {
            self.act(Ask::Focus)
        }
    }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        self.all.root().cast()
    }
}

impl IRawElementProviderFragmentRoot_Impl for Element_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let mut p = POINT { x: x as i32, y: y as i32 };
        if let Some(w) = self.all.hwnd() {
            unsafe {
                let _ = ScreenToClient(w, &mut p);
            }
        }
        let at = self.all.tree().at(p.x as f32, p.y as f32);
        Ok(self.all.element(at))
    }
    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        let focus = self.all.tree().focus;
        focus.map_or_else(none, |id| Ok(self.all.element(Some(id))))
    }
}

impl IInvokeProvider_Impl for Element_Impl {
    fn Invoke(&self) -> Result<()> {
        self.act(Ask::Press)
    }
}
impl IToggleProvider_Impl for Element_Impl {
    fn Toggle(&self) -> Result<()> {
        self.act(Ask::Press)
    }
    fn ToggleState(&self) -> Result<ToggleState> {
        Ok(if self.node()?.on == Some(true) { ToggleState_On } else { ToggleState_Off })
    }
}
impl IExpandCollapseProvider_Impl for Element_Impl {
    fn Expand(&self) -> Result<()> {
        if self.node()?.opens == Some(true) {
            Ok(())
        } else {
            self.act(Ask::Press)
        }
    }
    fn Collapse(&self) -> Result<()> {
        // Going back to the line closes what came out of it.
        if self.node()?.opens == Some(true) {
            self.act(Ask::Focus)
        } else {
            Ok(())
        }
    }
    fn ExpandCollapseState(&self) -> Result<ExpandCollapseState> {
        Ok(expanded(self.node()?.opens == Some(true)))
    }
}
impl IRangeValueProvider_Impl for Element_Impl {
    fn SetValue(&self, v: f64) -> Result<()> {
        self.act(|id| Ask::Slide(id, v as f32))
    }
    fn Value(&self) -> Result<f64> {
        Ok(self.range()?.value as f64)
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok((self.node()?.role != Role::Slider).into())
    }
    fn Maximum(&self) -> Result<f64> {
        Ok(self.range()?.max as f64)
    }
    fn Minimum(&self) -> Result<f64> {
        Ok(self.range()?.min as f64)
    }
    fn LargeChange(&self) -> Result<f64> {
        self.range().map(|r| (r.max - r.min) as f64 / 10.0)
    }
    fn SmallChange(&self) -> Result<f64> {
        self.range().map(|r| r.step as f64)
    }
}
impl IValueProvider_Impl for Element_Impl {
    fn SetValue(&self, v: &PCWSTR) -> Result<()> {
        let s = if v.is_null() { String::new() } else { unsafe { v.to_string() }.unwrap_or_default() };
        self.act(|id| Ask::Write(id, s))
    }
    fn Value(&self) -> Result<BSTR> {
        Ok(self.node()?.value.unwrap_or_default().into())
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok((!self.node()?.can_act).into())
    }
}
impl ISelectionItemProvider_Impl for Element_Impl {
    fn Select(&self) -> Result<()> {
        let n = self.node()?;
        // A row does something when it is pressed; choosing it only goes there, unless rows are there to be chosen.
        if n.picks {
            self.act(|id| Ask::Choose(id, Choose::Only))
        } else if n.role == Role::Row {
            self.act(Ask::Focus)
        } else {
            self.act(Ask::Press)
        }
    }
    fn AddToSelection(&self) -> Result<()> {
        self.change(Choose::Add)
    }
    fn RemoveFromSelection(&self) -> Result<()> {
        self.change(Choose::Remove)
    }
    fn IsSelected(&self) -> Result<BOOL> {
        Ok((self.node()?.on == Some(true)).into())
    }
    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        self.node()?.parent.map_or_else(none, |id| self.all.element(Some(id)).cast())
    }
}
impl IScrollItemProvider_Impl for Element_Impl {
    fn ScrollIntoView(&self) -> Result<()> {
        self.all.ask(Ask::Show(self.node()?.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_shapes::rect;

    fn node(id: &str, parent: Option<&str>, role: Role) -> Node {
        Node {
            id: id.into(),
            parent: parent.map(Id::from),
            area: rect(0.0, 0.0, 10.0, 10.0),
            hidden: false,
            name: id.into(),
            role,
            value: None,
            range: None,
            on: None,
            opens: None,
            enabled: true,
            can_act: true,
            focusable: true,
            secret: false,
            picks: false,
            place: None,
        }
    }
    fn tree() -> Tree {
        let slider = Node { range: Some(Range { value: 0.4, min: 0.0, max: 1.0, step: 0.1 }), area: rect(50.0, 0.0, 10.0, 10.0), ..node("slider", None, Role::Slider) };
        let switch = Node { on: Some(true), ..node("switch", Some("row1"), Role::Switch) };
        let off = Node { enabled: false, can_act: false, ..node("off", None, Role::Button) };
        Tree {
            name: "Window".into(),
            nodes: vec![node("list", None, Role::List), node("row1", Some("list"), Role::Row), switch, node("row2", Some("list"), Role::Row), slider, off],
            focus: Some("row2".into()),
        }
    }
    fn name(e: &IRawElementProviderFragment) -> String {
        let v = unsafe { e.cast::<IRawElementProviderSimple>().unwrap().GetPropertyValue(UIA_NamePropertyId) }.unwrap();
        BSTR::try_from(&v).unwrap().to_string()
    }

    #[test]
    fn uia_can_walk_through_everything() {
        let all = Shared::new(HWND::default(), 0);
        all.publish(tree());
        // The same calls that UI Automation makes, on the same objects.
        let root: IRawElementProviderFragment = all.root().cast().unwrap();
        fn walk(e: &IRawElementProviderFragment, out: &mut Vec<String>) {
            out.push(name(e));
            let mut kid = unsafe { e.Navigate(NavigateDirection_FirstChild) };
            while let Ok(k) = kid {
                assert_eq!(name(&unsafe { k.Navigate(NavigateDirection_Parent) }.unwrap()), name(e));
                walk(&k, out);
                kid = unsafe { k.Navigate(NavigateDirection_NextSibling) };
            }
        }
        let mut seen = vec![];
        walk(&root, &mut seen);
        assert_eq!(seen, ["Window", "list", "row1", "switch", "row2", "slider", "off"]);
        let root: IRawElementProviderFragmentRoot = root.cast().unwrap();
        assert_eq!(name(&unsafe { root.GetFocus() }.unwrap()), "row2");
        assert_eq!(name(&unsafe { root.ElementProviderFromPoint(55.0, 5.0) }.unwrap()), "slider");
    }
    #[test]
    fn uia_asks_and_the_window_does() {
        let all = Shared::new(HWND::default(), 0);
        all.publish(tree());
        let get = |id: &str, p: UIA_PATTERN_ID| unsafe { all.element(Some(id.into())).cast::<IRawElementProviderSimple>().unwrap().GetPatternProvider(p) };
        let slider: IRangeValueProvider = get("slider", UIA_RangeValuePatternId).unwrap().cast().unwrap();
        let switch: IToggleProvider = get("switch", UIA_TogglePatternId).unwrap().cast().unwrap();
        let row: IInvokeProvider = get("row1", UIA_InvokePatternId).unwrap().cast().unwrap();
        assert!(get("slider", UIA_InvokePatternId).is_err() && get("off", UIA_InvokePatternId).is_err());
        unsafe {
            assert_eq!(switch.ToggleState().unwrap(), ToggleState_On);
            assert!((slider.Value().unwrap() - 0.4).abs() < 1e-6);
            slider.SetValue(0.7).unwrap();
            switch.Toggle().unwrap();
            row.Invoke().unwrap();
            assert!(all.element(Some("off".into())).SetFocus().is_err(), "switched off");
        }
        assert_eq!(all.asks(), [Ask::Slide("slider".into(), 0.7), Ask::Press("switch".into()), Ask::Press("row1".into())]);
        // What a screen reader still holds when the control is gone says so instead of guessing.
        all.publish(Tree::default());
        assert_eq!(unsafe { switch.ToggleState() }.unwrap_err().code().0 as u32, UIA_E_ELEMENTNOTAVAILABLE);
    }
    #[test]
    fn uia_chooses_without_opening_where_several_can_be_chosen() {
        let all = Shared::new(HWND::default(), 0);
        let row = |id: &str, picks| Node { on: Some(false), picks, ..node(id, None, Role::Row) };
        all.publish(Tree { name: "Window".into(), nodes: vec![row("file", true), row("other", false)], focus: None });
        let get = |id: &str| -> ISelectionItemProvider {
            let e = all.element(Some(id.into())).cast::<IRawElementProviderSimple>().unwrap();
            unsafe { e.GetPatternProvider(UIA_SelectionItemPatternId) }.unwrap().cast().unwrap()
        };
        let (file, other) = (get("file"), get("other"));
        unsafe {
            file.Select().unwrap();
            file.AddToSelection().unwrap();
            file.RemoveFromSelection().unwrap();
            other.Select().unwrap();
            assert!(other.AddToSelection().is_err() && other.RemoveFromSelection().is_err());
        }
        let of = |how| Ask::Choose("file".into(), how);
        assert_eq!(all.asks(), [of(Choose::Only), of(Choose::Add), of(Choose::Remove), Ask::Focus("other".into())]);
    }
    #[test]
    fn uia_says_what_is_ticked_in_a_menu_and_what_opens_another() {
        let all = Shared::new(HWND::default(), 0);
        let line = |id: &str, on, opens| Node { on, opens, ..node(id, None, Role::MenuLine) };
        let menu = |open| Tree { name: "Menu".into(), nodes: vec![line("plain", None, None), line("ticked", Some(true), None), line("more", None, Some(open))], focus: None };
        all.publish(menu(false));
        let get = |id: &str, p: UIA_PATTERN_ID| unsafe { all.element(Some(id.into())).cast::<IRawElementProviderSimple>().unwrap().GetPatternProvider(p) };
        assert!(get("plain", UIA_TogglePatternId).is_err() && get("plain", UIA_ExpandCollapsePatternId).is_err());
        let ticked: IToggleProvider = get("ticked", UIA_TogglePatternId).unwrap().cast().unwrap();
        let more: IExpandCollapseProvider = get("more", UIA_ExpandCollapsePatternId).unwrap().cast().unwrap();
        unsafe {
            assert_eq!((ticked.ToggleState().unwrap(), more.ExpandCollapseState().unwrap()), (ToggleState_On, ExpandCollapseState_Collapsed));
            more.Collapse().unwrap();
            more.Expand().unwrap();
            all.publish(menu(true));
            assert_eq!(more.ExpandCollapseState().unwrap(), ExpandCollapseState_Expanded);
            more.Expand().unwrap();
            more.Collapse().unwrap();
        }
        assert_eq!(all.asks(), [Ask::Press("more".into()), Ask::Focus("more".into())]);
        assert_eq!(changes(&menu(false), &menu(true)), [News::Open("more".into(), true)]);
    }
    #[test]
    fn uia_hears_of_changes_and_not_of_places() {
        let old = tree();
        let mut new = tree();
        new.nodes[1].area = rect(0.0, 500.0, 10.0, 10.0);
        assert_eq!(changes(&old, &new), []);
        new.nodes[2].on = Some(false);
        new.nodes[4].range.as_mut().unwrap().value = 0.5;
        new.nodes.push(node("careful", None, Role::Note));
        new.focus = Some("list".into());
        assert_eq!(changes(&old, &new), [News::Shape, News::Toggle("switch".into(), false), News::Level("slider".into(), 0.5), News::Note("careful".into()), News::Focus("list".into())]);
    }
    #[test]
    fn uia_never_reads_out_a_secret() {
        let mut t = tree();
        t.nodes.push(Node { secret: true, value: Some(String::new()), ..node("password", None, Role::Field) });
        let mut later = t.clone();
        later.nodes.last_mut().unwrap().value = Some("x".into());
        assert_eq!(changes(&t, &later), []);
    }
}
