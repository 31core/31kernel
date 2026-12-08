/*! A temporary file system */

use crate::{
    path::Path,
    vfs::{FileStat, FileSystem, FileType, FsError},
};
use alloc::{
    collections::BTreeMap,
    string::{String, ToString},
    vec::Vec,
};

struct TmpFsFile {
    name: String,
    data: Vec<u8>,
}

impl TmpFsFile {
    fn new<S>(name: S) -> Self
    where
        S: ToString,
    {
        Self {
            name: name.to_string(),
            data: Vec::new(),
        }
    }
}

#[derive(Default)]
struct TmpFsDir {
    name: String,
    children: Vec<TmpFsDir>,
    files: Vec<u64>, // u64 for inode number
}

impl TmpFsDir {
    fn new<S>(name: S) -> Self
    where
        S: ToString,
    {
        Self {
            name: name.to_string(),
            children: Vec::new(),
            files: Vec::new(),
        }
    }
}

impl TmpFsDir {
    fn get_parent_dir(&mut self, path: &Path) -> Result<&mut TmpFsDir, FsError> {
        debug_assert!(path.is_absolute());

        let mut parent_dir = self;
        let parent_path = path.parent().ok_or(FsError::Other)?;
        for dir in parent_path.iter() {
            let next_dir = parent_dir
                .children
                .iter_mut()
                .find(|d| d.name == dir)
                .ok_or(FsError::NoSuchFile)?;
            parent_dir = next_dir;
        }

        Ok(parent_dir)
    }

    fn ensure_dir_not_exists(&self, file_name: &str) -> Result<(), FsError> {
        for dir in &self.children {
            if dir.name == file_name {
                return Err(FsError::AlreadyExists);
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct TmpFS {
    root: TmpFsDir,
    inodes: BTreeMap<u64, TmpFsFile>,
}

impl TmpFS {
    fn ensure_file_not_exists(&mut self, path: &Path) -> Result<(), FsError> {
        let file_name = path.file_name().ok_or(FsError::Other)?;
        let parent_dir = self.root.get_parent_dir(path)?;

        for inode in &parent_dir.files {
            if self
                .inodes
                .get(inode)
                .is_some_and(|file| file.name == file_name)
            {
                return Err(FsError::AlreadyExists);
            }
        }
        Ok(())
    }
}

impl FileSystem for TmpFS {
    fn create(&mut self, path: &Path) -> Result<u64, FsError> {
        debug_assert!(path.is_absolute());

        self.ensure_file_not_exists(path)?;

        let file_name = path.file_name().ok_or(FsError::Other)?;
        let parent_dir = self.root.get_parent_dir(path)?;
        parent_dir.ensure_dir_not_exists(file_name)?;

        let inode = if let Some(inode) = self.inodes.keys().max() {
            *inode + 1
        } else {
            0
        };
        let file = TmpFsFile::new(file_name);
        self.inodes.insert(inode, file);
        parent_dir.files.push(inode);
        Ok(inode)
    }
    fn open(&mut self, path: &Path) -> Result<u64, FsError> {
        debug_assert!(path.is_absolute());

        let file_name = path.file_name().ok_or(FsError::Other)?;
        let parent_dir = self.root.get_parent_dir(path)?;

        for inode in &parent_dir.files {
            if self
                .inodes
                .get(inode)
                .is_some_and(|file| file.name == file_name)
            {
                return Ok(*inode);
            }
        }

        Err(FsError::NoSuchFile)
    }
    fn read(&mut self, inode: u64, mut buf: &mut [u8], mut offset: u64) -> Result<u64, FsError> {
        let file = self.inodes.get(&inode).ok_or(FsError::NoSuchFile)?;

        let buf_size = buf.len();
        while offset < file.data.len() as u64 {
            buf[0] = file.data[offset as usize];
            buf = &mut buf[1..];
            offset += 1;
        }
        Ok((buf_size - buf.len()) as u64)
    }
    fn write(&mut self, inode: u64, buf: &[u8], offset: u64) -> Result<u64, FsError> {
        let file = self.inodes.get_mut(&inode).ok_or(FsError::NoSuchFile)?;

        if offset as usize + buf.len() > file.data.len() {
            file.data.resize(offset as usize + buf.len(), 0);
        }
        file.data[offset as usize..offset as usize + buf.len()].copy_from_slice(buf);
        Ok(buf.len() as u64)
    }
    fn remove(&mut self, path: &Path) -> Result<(), FsError> {
        let base_name = path.file_name().ok_or(FsError::Other)?;
        let parent_dir = self.root.get_parent_dir(path)?;

        /* remove direactory */
        for (i, dir) in parent_dir.children.iter().enumerate() {
            if dir.name == base_name {
                if dir.children.is_empty() && dir.files.is_empty() {
                    parent_dir.children.remove(i);
                    return Ok(());
                } else {
                    return Err(FsError::NotEmpty);
                }
            }
        }

        /* remove file */
        for (i, file) in parent_dir.files.iter().enumerate() {
            if let Some(f) = self.inodes.get(file)
                && f.name == base_name
            {
                self.inodes.remove(file);
                parent_dir.files.remove(i);
                return Ok(());
            }
        }
        Ok(())
    }
    fn rename(&mut self, src: &Path, dst: &Path) -> Result<(), FsError> {
        let src_name = src.file_name().ok_or(FsError::Other)?;
        let dst_name = dst.file_name().ok_or(FsError::Other)?;

        let dst_parent_dir = self.root.get_parent_dir(dst)?;
        dst_parent_dir.ensure_dir_not_exists(dst_name)?;
        self.ensure_file_not_exists(dst)?;

        let src_parent_dir = self.root.get_parent_dir(src)?;

        /* move direactory */
        for (i, dir) in src_parent_dir.children.iter().enumerate() {
            if dir.name == src_name {
                let src_parent_dir = self.root.get_parent_dir(src)?;
                let mut dir = src_parent_dir.children.remove(i);
                dir.name = dst_name.to_string();

                let dst_parent_dir = self.root.get_parent_dir(dst)?;
                dst_parent_dir.children.push(dir);
                return Ok(());
            }
        }

        let src_parent_dir = self.root.get_parent_dir(src)?;

        /* move file */
        for (i, file) in src_parent_dir.files.iter().enumerate() {
            if let Some(f) = self.inodes.get(file)
                && f.name == src_name
            {
                let src_parent_dir = self.root.get_parent_dir(src)?;
                let inode = src_parent_dir.files.remove(i);

                let dst_parent_dir = self.root.get_parent_dir(dst)?;
                dst_parent_dir.files.push(inode);
                self.inodes.get_mut(&inode).unwrap().name = dst_name.to_string();
                return Ok(());
            }
        }
        Err(FsError::NoSuchFile)
    }
    fn list_dir(&mut self, path: &Path) -> Result<Vec<String>, FsError> {
        let parent_dir = self.root.get_parent_dir(path)?;
        Ok(parent_dir
            .children
            .iter()
            .map(|dir| dir.name.clone())
            .collect())
    }
    fn mkdir(&mut self, path: &Path) -> Result<u64, FsError> {
        let dir_name = path.file_name().ok_or(FsError::Other)?;
        let parent_dir = self.root.get_parent_dir(path)?;
        parent_dir.children.push(TmpFsDir::new(dir_name));
        Ok(0)
    }
    fn truncate(&mut self, inode: u64, new_size: u64) -> Result<(), FsError> {
        let file = self.inodes.get_mut(&inode).ok_or(FsError::NoSuchFile)?;
        file.data.resize(new_size as usize, 0);
        Ok(())
    }
    fn stat(&self, inode: u64) -> Result<FileStat, FsError> {
        let file = self.inodes.get(&inode).ok_or(FsError::NoSuchFile)?;

        let stat = FileStat {
            size: file.data.len() as u64,
            file_type: FileType::RegularFile,
            uid: 0,
            gid: 0,
            acl: 0,
            atime: 0,
            mtime: 0,
            ctime: 0,
        };
        Ok(stat)
    }
}
