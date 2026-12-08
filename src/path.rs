use alloc::{
    borrow::ToOwned,
    str::Split,
    string::{String, ToString},
    vec::Vec,
};
use core::{borrow::Borrow, ops::Deref, result::Result};

#[repr(transparent)]
pub struct Path {
    inner: str,
}

impl Path {
    pub fn new<S>(path: &S) -> &Self
    where
        S: AsRef<str> + ?Sized,
    {
        unsafe { &*(path.as_ref() as *const str as *const Path) }
    }
    pub fn iter(&self) -> PathIter<'_> {
        PathIter {
            inner: self.inner.split('/'),
        }
    }
    pub fn starts_with<P>(&self, other: P) -> bool
    where
        P: AsRef<Self>,
    {
        self.inner.starts_with(&other.as_ref().inner)
    }
    pub fn is_absolute(&self) -> bool {
        self.inner.starts_with("/")
    }
    pub fn file_name(&self) -> Option<&str> {
        self.iter().last()
    }
    pub fn parent(&self) -> Option<&Self> {
        let full_path = self.inner.trim_end_matches("/");
        let file_name = self.file_name()?;

        let parent_len = full_path.len() - file_name.len();
        if parent_len > 0 {
            Some(Self::new(&self.inner[..parent_len]))
        } else {
            None
        }
    }
    pub fn strip_prefix<P>(&self, prefix: P) -> Result<&Self, ()>
    where
        P: AsRef<Path>,
    {
        if self.starts_with(&prefix) {
            Ok(Self::new(&self.inner[prefix.as_ref().inner.len()..]))
        } else {
            Err(())
        }
    }
}

impl PartialEq for Path {
    fn eq(&self, other: &Self) -> bool {
        if self.is_absolute() != other.is_absolute() {
            return false;
        }

        let mut other_iter = other.iter();
        for a in self.iter() {
            if other_iter.next() != Some(a) {
                return false;
            }
        }

        other_iter.next().is_none()
    }
}

impl ToOwned for Path {
    type Owned = PathBuf;
    fn to_owned(&self) -> Self::Owned {
        PathBuf::new(&self.inner)
    }
}

impl AsRef<Path> for &str {
    fn as_ref(&self) -> &Path {
        Path::new(self)
    }
}

impl AsRef<Path> for PathBuf {
    fn as_ref(&self) -> &Path {
        Path::new(&self.inner)
    }
}

pub struct PathIter<'a> {
    inner: Split<'a, char>,
}

impl<'a> Iterator for PathIter<'a> {
    type Item = &'a str;
    fn next(&mut self) -> Option<Self::Item> {
        self.inner.find(|s| !s.is_empty() && *s != ".")
    }
}

pub struct PathBufIter {
    inner: Vec<String>,
}

impl IntoIterator for PathBuf {
    type Item = String;
    type IntoIter = PathBufIter;
    fn into_iter(self) -> Self::IntoIter {
        PathBufIter {
            inner: self
                .inner
                .split("/")
                .filter(|x| !x.is_empty() && *x != ".")
                .map(|x| x.to_owned())
                .collect::<Vec<String>>(),
        }
    }
}

impl Iterator for PathBufIter {
    type Item = String;
    fn next(&mut self) -> Option<Self::Item> {
        if !self.inner.is_empty() {
            Some(self.inner.remove(0))
        } else {
            None
        }
    }
}

#[derive(Clone)]
#[repr(transparent)]
pub struct PathBuf {
    inner: String,
}

impl PathBuf {
    pub fn new(path: &str) -> Self {
        Self {
            inner: path.to_string(),
        }
    }
}

impl Deref for PathBuf {
    type Target = Path;
    fn deref(&self) -> &Self::Target {
        Path::new(&self.inner)
    }
}

impl Borrow<Path> for PathBuf {
    fn borrow(&self) -> &Path {
        Path::new(&self.inner)
    }
}

impl PartialEq for PathBuf {
    fn eq(&self, other: &Self) -> bool {
        self.deref() == other.deref()
    }
}
