//! A place is a variable, or what a chain of steps from one reaches, such as `opts.on_done`
//! or `rows[i]`. The same steps always give the same number.
use crate::literal::Key;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Place(u32);

/// What the last step of a place is.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Step {
    Field(Vec<u8>),
    /// A field of `_G`. A field of another table can have the same name.
    Global(Vec<u8>),
    /// An item of a list, or a value of a map.
    Item,
    /// How many items a list has.
    Length,
}

impl Step {
    /// The step that a key makes. It is None for one that the code computes.
    pub fn of(key: Option<&Key>) -> Step {
        match key {
            Some(Key::String(name)) => Step::Field(name.clone()),
            _ => Step::Item,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum PlaceKey {
    Variable { file: u32, id: u32 },
    /// `_G`
    Globals,
    /// What the base holds under a key that the code writes out, such as `base['a b']`.
    Field(Place, KeyBits),
    /// What the base holds under the key that another place holds, as in `base[i]`.
    Item(Place, Place),
    /// `base[#base]`
    Last(Place),
    /// `#base`
    Length(Place),
    /// The number that much more than the one that the place holds, as in `i + 1`.
    Offset(Place, u64),
    /// Whether there is a value in the place.
    Presence(Place),
    /// Whether the number in the place is above 0.
    Positive(Place),
}

/// A key that can be hashed.
#[derive(Clone, PartialEq, Eq, Hash)]
enum KeyBits {
    String(Vec<u8>),
    Number(u64),
    Boolean(bool),
}

struct PlaceData {
    /// The number of a variable.
    variable: Option<u32>,
    base: Option<Place>,
    step: Option<Step>,
    /// Each place that this one is made of, with itself: `rows[i]` has `rows` and `i`.
    parts: Vec<Place>,
    /// The place whose value this one describes.
    about: Option<Place>,
}

#[derive(Default)]
pub struct Places {
    /// The number of each file with variables, by its path. An edit does not change it.
    files: HashMap<String, u32>,
    known: HashMap<PlaceKey, Place>,
    data: Vec<PlaceData>,
}

impl Places {
    fn get(&mut self, origin: PlaceKey, base: Option<Place>, step: Option<Step>, key: Option<Place>) -> Place {
        if let Some(place) = self.known.get(&origin) {
            return *place;
        }
        let place = Place(self.data.len() as u32);
        let mut parts = vec![place];
        for part in base.iter().chain(&key) {
            parts.extend(&self.data[part.0 as usize].parts);
        }
        let variable = match origin {
            PlaceKey::Variable { id, .. } => Some(id),
            _ => None,
        };
        let about = match origin {
            PlaceKey::Presence(of) | PlaceKey::Positive(of) => Some(of),
            _ => None,
        };
        self.data.push(PlaceData { variable, base, step, parts, about });
        self.known.insert(origin, place);
        place
    }

    /// The place as code. `name_of` names a variable by its number.
    pub fn show(&self, place: Place, name_of: &impl Fn(u32) -> String) -> String {
        let show = |place: &Place| self.show(*place, name_of);
        let (key, _) = self.known.iter().find(|(_, known)| **known == place).expect("each place has a key");
        match key {
            PlaceKey::Variable { id, .. } => name_of(*id),
            PlaceKey::Globals => "_G".into(),
            PlaceKey::Field(base, KeyBits::String(name)) => {
                format!("{}.{}", show(base), String::from_utf8_lossy(name))
            }
            PlaceKey::Field(base, KeyBits::Number(bits)) => format!("{}[{}]", show(base), f64::from_bits(*bits)),
            PlaceKey::Field(base, KeyBits::Boolean(value)) => format!("{}[{value}]", show(base)),
            PlaceKey::Item(base, key) => format!("{}[{}]", show(base), show(key)),
            PlaceKey::Last(base) => format!("{0}[#{0}]", show(base)),
            PlaceKey::Length(list) => format!("#{}", show(list)),
            PlaceKey::Offset(from, bits) => format!("{} + {}", show(from), f64::from_bits(*bits)),
            PlaceKey::Presence(of) => format!("(presence of {})", show(of)),
            PlaceKey::Positive(of) => format!("({} > 0)", show(of)),
        }
    }

    pub fn file_number(&mut self, path: &str) -> u32 {
        let next = self.files.len() as u32;
        *self.files.entry(path.to_string()).or_insert(next)
    }

    /// Each file numbers its variables from zero, so a variable needs the number of its file too.
    pub fn variable(&mut self, file: u32, id: u32) -> Place {
        self.get(PlaceKey::Variable { file, id }, None, None, None)
    }

    /// A global is a field of `_G`, so `conf` and `_G.conf` are one place.
    pub fn global(&mut self, name: &Key) -> Place {
        let globals = self.get(PlaceKey::Globals, None, None, None);
        if *name == Key::String(b"_G".to_vec()) { globals } else { self.field(globals, name) }
    }

    pub fn field(&mut self, base: Place, key: &Key) -> Place {
        let bits = match key {
            Key::String(name) => KeyBits::String(name.clone()),
            Key::Number(number) => KeyBits::Number(number.to_bits()),
            Key::Boolean(value) => KeyBits::Boolean(*value),
        };
        let step = match key {
            Key::String(name) if self.known.get(&PlaceKey::Globals) == Some(&base) => Step::Global(name.clone()),
            _ => Step::of(Some(key)),
        };
        self.get(PlaceKey::Field(base, bits), Some(base), Some(step), None)
    }

    pub fn item(&mut self, base: Place, key: Place) -> Place {
        self.get(PlaceKey::Item(base, key), Some(base), Some(Step::Item), Some(key))
    }

    pub fn last(&mut self, base: Place) -> Place {
        self.get(PlaceKey::Last(base), Some(base), Some(Step::Item), None)
    }

    pub fn length(&mut self, list: Place) -> Place {
        self.get(PlaceKey::Length(list), Some(list), Some(Step::Length), None)
    }

    pub fn offset(&mut self, place: Place, delta: f64) -> Place {
        self.get(PlaceKey::Offset(place, delta.to_bits()), None, None, Some(place))
    }

    pub fn presence(&mut self, place: Place) -> Place {
        self.get(PlaceKey::Presence(place), None, None, Some(place))
    }

    pub fn positive(&mut self, place: Place) -> Place {
        self.get(PlaceKey::Positive(place), None, None, Some(place))
    }

    /// The place whose value `place` describes, so whatever may change that value ends what was
    /// known here.
    pub fn about(&self, place: Place) -> Option<Place> {
        self.data[place.0 as usize].about
    }

    /// Nothing for a variable or `_G`.
    pub fn step(&self, place: Place) -> Option<&Step> {
        self.data[place.0 as usize].step.as_ref()
    }

    /// The place of the table that has this one.
    pub fn base(&self, place: Place) -> Option<Place> {
        self.data[place.0 as usize].base
    }

    /// The number of the variable that `place` is, or None for what a step leads to.
    pub fn variable_at(&self, place: Place) -> Option<u32> {
        self.data[place.0 as usize].variable
    }

    /// Each variable that `place` is made of, by its number: `rows[i]` has those of `rows` and `i`.
    pub fn variables_of(&self, place: Place) -> Vec<u32> {
        self.data[place.0 as usize].parts.iter().filter_map(|part| self.data[part.0 as usize].variable).collect()
    }

    /// Whether a change of `part` can change what `place` means.
    pub fn depends(&self, place: Place, part: Place) -> bool {
        self.data[place.0 as usize].parts.contains(&part)
    }

    /// Whether the way to `place` goes through an item of a list.
    pub fn goes_through_item(&self, place: Place) -> bool {
        self.data[place.0 as usize].parts.iter().any(|part| self.data[part.0 as usize].step == Some(Step::Item))
    }
}
