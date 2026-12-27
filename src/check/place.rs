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
    /// An item of a list, or a value of a map.
    Item,
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Origin {
    Variable(u32),
    Global(Vec<u8>),
    /// What the base holds under a key that the code writes out, such as `base['a b']`.
    Field(Place, KeyBits),
    /// What the base holds under the key that another place holds, as in `base[i]`.
    Item(Place, Place),
    /// `base[#base]`
    Last(Place),
    /// The number that much more than the one that the place holds, as in `i + 1`.
    Offset(Place, u64),
}

/// A key that can be hashed.
#[derive(Clone, PartialEq, Eq, Hash)]
enum KeyBits {
    String(Vec<u8>),
    Number(u64),
    Boolean(bool),
}

struct Data {
    base: Option<Place>,
    step: Option<Step>,
    /// Each place that this one is made of, with itself: `rows[i]` has `rows` and `i`.
    parts: Vec<Place>,
}

#[derive(Default)]
pub struct Places {
    known: HashMap<Origin, Place>,
    data: Vec<Data>,
}

impl Places {
    fn get(&mut self, origin: Origin, base: Option<Place>, step: Option<Step>, key: Option<Place>) -> Place {
        if let Some(place) = self.known.get(&origin) {
            return *place;
        }
        let place = Place(self.data.len() as u32);
        let mut parts = vec![place];
        for part in base.iter().chain(&key) {
            parts.extend(&self.data[part.0 as usize].parts);
        }
        self.data.push(Data { base, step, parts });
        self.known.insert(origin, place);
        place
    }

    pub fn variable(&mut self, id: u32) -> Place {
        self.get(Origin::Variable(id), None, None, None)
    }

    pub fn global(&mut self, name: &[u8]) -> Place {
        self.get(Origin::Global(name.to_vec()), None, None, None)
    }

    pub fn field(&mut self, base: Place, key: &Key) -> Place {
        let (bits, step) = match key {
            Key::String(name) => (KeyBits::String(name.clone()), Step::Field(name.clone())),
            Key::Number(number) => (KeyBits::Number(number.to_bits()), Step::Item),
            Key::Boolean(value) => (KeyBits::Boolean(*value), Step::Item),
        };
        self.get(Origin::Field(base, bits), Some(base), Some(step), None)
    }

    pub fn item(&mut self, base: Place, key: Place) -> Place {
        self.get(Origin::Item(base, key), Some(base), Some(Step::Item), Some(key))
    }

    pub fn last(&mut self, base: Place) -> Place {
        self.get(Origin::Last(base), Some(base), Some(Step::Item), None)
    }

    pub fn offset(&mut self, place: Place, delta: f64) -> Place {
        self.get(Origin::Offset(place, delta.to_bits()), None, None, Some(place))
    }

    /// Nothing for a variable.
    pub fn step(&self, place: Place) -> Option<&Step> {
        self.data[place.0 as usize].step.as_ref()
    }

    /// The place of the table that has this one.
    pub fn base(&self, place: Place) -> Option<Place> {
        self.data[place.0 as usize].base
    }

    /// Whether a change of `part` can change what `place` means.
    pub fn depends(&self, place: Place, part: Place) -> bool {
        self.data[place.0 as usize].parts.contains(&part)
    }

    /// Whether the way to `place` goes through an item of `list`, or of any list.
    pub fn goes_through_item(&self, place: Place, list: Option<Place>) -> bool {
        self.data[place.0 as usize].parts.iter().any(|part| {
            let part = &self.data[part.0 as usize];
            part.step == Some(Step::Item) && (list.is_none() || part.base == list)
        })
    }
}
