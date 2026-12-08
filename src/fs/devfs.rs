/*!
 * devfs filesystem usually mounted on `/dev`
 */

use crate::{
    device::DEVICE_MGR,
    kmsg::KMSG,
    lock_uinit,
    path::Path,
    rand::{GLOBAL_RNG, RandomGenerator},
    vfs::{FileStat, FileSystem, FileType, FsError},
};
use alloc::{
    collections::BTreeMap,
    string::{String, ToString},
    vec::Vec,
};
use core::result::Result;

pub const CHAR_DEV_MAJOR: usize = 1;

enum DeviceType {
    Char,
    Block,
}

struct DeviceFile {
    name: String,
    dev_type: DeviceType,
    id: (usize, usize),
}

const DEVFS_FILES: [&str; 5] = ["zero", "null", "kmsg", "random", "urandom"];

pub struct DevFS {
    device_files: BTreeMap<u64, DeviceFile>,
}

impl DevFS {
    fn get_dev_by_inode(&self, inode: u64) -> Result<&DeviceFile, FsError> {
        self.device_files.get(&inode).ok_or(FsError::NoSuchFile)
    }
}

impl Default for DevFS {
    fn default() -> Self {
        let mut device_files = BTreeMap::new();

        for (i, file_name) in DEVFS_FILES.iter().enumerate() {
            let dev_file = DeviceFile {
                name: file_name.to_string(),
                dev_type: DeviceType::Char,
                id: (CHAR_DEV_MAJOR, i),
            };
            device_files.insert(i as u64, dev_file);
        }

        Self { device_files }
    }
}

impl FileSystem for DevFS {
    fn create(&mut self, _path: &Path) -> Result<u64, FsError> {
        Err(FsError::NotSupported)
    }
    fn open(&mut self, path: &Path) -> Result<u64, FsError> {
        let parent_path = path.parent().ok_or(FsError::NoSuchFile)?;
        if parent_path != Path::new("/") {
            return Err(FsError::NoSuchFile);
        }
        let dev = path.file_name().ok_or(FsError::NoSuchFile)?;

        let inode = self
            .device_files
            .iter()
            .find_map(|(inode, file_name)| (file_name.name.as_str() == dev).then_some(*inode))
            .ok_or(FsError::NoSuchFile)?;

        Ok(inode)
    }
    fn read(&mut self, inode: u64, buf: &mut [u8], mut offset: u64) -> Result<u64, FsError> {
        let dev_file = self.get_dev_by_inode(inode)?;
        match dev_file.name.as_str() {
            "zero" => {
                buf.fill(0);

                Ok(buf.len() as u64)
            }
            "kmsg" => {
                let mut buf_off = 0;
                let kmsg = KMSG.lock();
                for msg_entry in kmsg.get_messages() {
                    if buf_off == buf.len() {
                        break;
                    }

                    let msg = msg_entry.to_string();

                    if offset >= msg.len() as u64 {
                        offset -= msg.len() as u64;
                    } else {
                        let read_size =
                            core::cmp::min(buf.len() - buf_off, msg.len() - offset as usize);
                        buf[buf_off..buf_off + read_size].copy_from_slice(
                            &msg.as_bytes()[offset as usize..offset as usize + read_size],
                        );
                        buf_off += read_size;
                        offset = 0;
                    }
                }

                Ok(buf_off as u64)
            }
            "random" | "urandom" => {
                unsafe {
                    (*(&raw mut GLOBAL_RNG)).assume_init_mut().gen_bytes(buf);
                }
                Ok(buf.len() as u64)
            }
            _ => Err(FsError::PermissionDenied), // unreadable device
        }
    }
    fn write(&mut self, inode: u64, buf: &[u8], _offset: u64) -> Result<u64, FsError> {
        let dev_file = self.get_dev_by_inode(inode)?;
        let (_major, minor) = dev_file.id;
        match dev_file.name.as_str() {
            "null" => Ok(buf.len() as u64),
            _ => {
                unsafe {
                    lock_uinit!(DEVICE_MGR).char_devs[minor]
                        .print_str(&String::from_utf8_lossy(buf));
                }
                Ok(buf.len() as u64)
            }
        }
    }
    fn remove(&mut self, _path: &Path) -> Result<(), FsError> {
        Err(FsError::NotSupported)
    }
    fn rename(&mut self, _src: &Path, _dst: &Path) -> Result<(), FsError> {
        Err(FsError::NotSupported)
    }
    fn list_dir(&mut self, _path: &Path) -> Result<Vec<String>, FsError> {
        Ok(self
            .device_files
            .values()
            .map(|dev| dev.name.clone())
            .collect())
    }
    fn mkdir(&mut self, _path: &Path) -> Result<u64, FsError> {
        Err(FsError::NotSupported)
    }
    fn truncate(&mut self, _inode: u64, _new_size: u64) -> Result<(), FsError> {
        Err(FsError::NotSupported)
    }
    fn stat(&self, inode: u64) -> Result<FileStat, FsError> {
        let dev_file = self.get_dev_by_inode(inode)?;

        let file_type = match dev_file.dev_type {
            DeviceType::Char => FileType::CharDev,
            DeviceType::Block => FileType::BlockDev,
        };
        let file_stat = FileStat {
            size: 0,
            file_type,
            uid: 0,
            gid: 0,
            acl: 0,
            atime: 0,
            mtime: 0,
            ctime: 0,
        };
        Ok(file_stat)
    }
    fn mknod(
        &mut self,
        path: &Path,
        _file_type: FileType,
        id: (usize, usize),
    ) -> Result<(), FsError> {
        let dev = path
            .iter()
            .collect::<Vec<&str>>()
            .first()
            .copied()
            .ok_or(FsError::NoSuchFile)?;
        self.add_device(dev, id);
        Ok(())
    }
}

impl DevFS {
    pub fn add_device<S>(&mut self, name: S, id: (usize, usize))
    where
        S: Into<String>,
    {
        let name = name.into();
        if self
            .device_files
            .values()
            .find(|dev| dev.name == name)
            .is_some()
        {
            return;
        }
        let inode = *self.device_files.keys().max().unwrap_or(&0);
        let dev_file = DeviceFile {
            name: name.to_string(),
            dev_type: DeviceType::Char,
            id,
        };
        self.device_files.insert(inode, dev_file);
    }
}
