//! A table that can lie over another one, which it leaves as it is.
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;

pub struct Layer<K, V> {
    own: RefCell<HashMap<K, V>>,
    below: Option<Rc<Layer<K, V>>>,
}

impl<K, V> Default for Layer<K, V> {
    fn default() -> Self {
        Layer { own: RefCell::default(), below: None }
    }
}

impl<K: Eq + Hash, V: Clone> Layer<K, V> {
    pub fn over(below: &Rc<Layer<K, V>>) -> Layer<K, V> {
        Layer { own: RefCell::default(), below: Some(below.clone()) }
    }

    pub fn get(&self, key: &K) -> Option<V> {
        let own = self.own.borrow().get(key).cloned();
        own.or_else(|| self.below.as_ref()?.get(key))
    }

    pub fn set(&self, key: K, value: V) {
        self.own.borrow_mut().insert(key, value);
    }
}
