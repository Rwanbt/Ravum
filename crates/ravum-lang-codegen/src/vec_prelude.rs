pub trait RvVec<T> {
    fn rv_insert(&mut self, index: usize, value: T);
    fn rv_remove(&mut self, index: usize) -> T;
}

impl<T> RvVec<T> for Vec<T> {
    #[track_caller]
    fn rv_insert(&mut self, index: usize, value: T) {
        let len = self.len();
        if index > len {
            panic!("index out of bounds: the len is {len} but the index is {index}");
        }
        self.insert(index, value);
    }

    #[track_caller]
    fn rv_remove(&mut self, index: usize) -> T {
        let len = self.len();
        if index >= len {
            panic!("index out of bounds: the len is {len} but the index is {index}");
        }
        self.remove(index)
    }
}
