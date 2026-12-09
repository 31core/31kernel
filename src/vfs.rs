/*! Virtual File System */

use crate::{
    fs::devfs::DevFS,
    global::GlobalUninit,
    path::{Path, PathBuf},
};
use alloc::{borrow::ToOwned, boxed::Box, collections::BTreeMap, string::String, vec::Vec};
use core::{mem::MaybeUninit, result::Result};
use spinlock::Spinlock;

pub static ROOT_VFS: GlobalUninit<VirtualFileSystem> = Spinlock::new(MaybeUninit::uninit());

pub fn vfs_init() {
    unsafe {
        let mut rootfs = ROOT_VFS.lock();
        *rootfs = MaybeUninit::new(VirtualFileSystem::default());
        rootfs
            .assume_init_mut()
            .mount(Box::<DevFS>::default(), "/dev");
    }
}

#[derive(Debug)]
pub enum VfsError {
    NotMounted,
    FsBusy,
    FsError(FsError),
}

#[derive(Debug)]
pub enum FsError {
    /** A attempt was made to create a file or directory if it exists. */
    AlreadyExists,
    /** A file or directory was not found. */
    NoSuchFile,
    /** Operation is not supported by the file system. */
    NotSupported,
    /** No permission to access a file or directory. */
    PermissionDenied,
    /** Atempting to remove a non-empty directory. */
    NotEmpty,
    Other,
}

#[derive(Debug)]
pub struct VfsFile {
    inode: u64,
    offset: u64,
    fs_id: usize,
}

impl VfsFile {
    pub fn lseek(&mut self, position: u64) {
        self.offset = position;
    }
}

struct FsInfo {
    mount_point: PathBuf,
    opened_files: usize,
    fs_instance: Box<dyn FileSystem>,
}

#[derive(Default)]
pub struct VirtualFileSystem {
    max_id: usize,
    fs_info: BTreeMap<usize, FsInfo>,
}

unsafe impl Send for VirtualFileSystem {}

impl VirtualFileSystem {
    fn find_mount_point(&mut self, path: &Path) -> Option<(usize, &mut FsInfo)> {
        let mut found_fs: Option<(usize, &mut FsInfo)> = None; // (fs_id, fs_info)

        for (fs_id, fs_info) in self.fs_info.iter_mut() {
            if path.starts_with(&fs_info.mount_point) {
                /* `fs_info.mount_point.starts_with(info.mount_point)` means len(fs_info.mount_point) > len(info.mount_point),
                that this mount point is longer than currently found mount point */
                if found_fs
                    .as_ref()
                    .is_some_and(|(_, info)| fs_info.mount_point.starts_with(&info.mount_point))
                    || found_fs.is_none()
                {
                    found_fs = Some((*fs_id, fs_info));
                }
            }
        }

        found_fs
    }
}

impl VirtualFileSystem {
    pub fn create<P>(&mut self, path: P) -> Result<VfsFile, VfsError>
    where
        P: AsRef<Path>,
    {
        let path = path.as_ref();
        debug_assert!(path.is_absolute());

        let found_fs = self.find_mount_point(path);
        let (fs_id, fs_info) = found_fs.ok_or(VfsError::NotMounted)?;

        let path_in_fs = path.strip_prefix(&fs_info.mount_point).unwrap();
        let inode = fs_info
            .fs_instance
            .create(path_in_fs)
            .map_err(VfsError::FsError)?;

        Ok(VfsFile {
            inode,
            offset: 0,
            fs_id,
        })
    }
    pub fn open<P>(&mut self, path: P) -> Result<VfsFile, VfsError>
    where
        P: AsRef<Path>,
    {
        let path = path.as_ref();
        debug_assert!(path.is_absolute());

        let found_fs = self.find_mount_point(path);
        let (fs_id, fs_info) = found_fs.ok_or(VfsError::NotMounted)?;

        let path_in_fs = path.strip_prefix(&fs_info.mount_point).unwrap();
        let inode = fs_info
            .fs_instance
            .open(path_in_fs)
            .map_err(VfsError::FsError)?;
        fs_info.opened_files += 1;

        Ok(VfsFile {
            inode,
            offset: 0,
            fs_id,
        })
    }
    pub fn mount<P>(&mut self, fs: Box<dyn FileSystem>, mount_point: P)
    where
        P: AsRef<Path>,
    {
        let mount_point = mount_point.as_ref().to_owned();
        debug_assert!(mount_point.is_absolute());

        let fs_info = FsInfo {
            mount_point,
            opened_files: 0,
            fs_instance: fs,
        };
        self.fs_info.insert(self.max_id, fs_info);
        self.max_id += 1;
    }
    pub fn umount<P>(&mut self, mount_point: P) -> Result<(), VfsError>
    where
        P: AsRef<Path>,
    {
        let (fs_id, fs_info) = self
            .fs_info
            .iter()
            .find_map(|(fs_id, fs_info)| {
                (fs_info.mount_point.as_ref() == mount_point.as_ref()).then_some((*fs_id, fs_info))
            })
            .ok_or(VfsError::NotMounted)?;

        if fs_info.opened_files == 0 {
            self.fs_info.remove(&fs_id);

            Ok(())
        } else {
            Err(VfsError::FsBusy)
        }
    }
    pub fn get_fs_mut<P>(&mut self, mount_point: P) -> Option<&mut Box<dyn FileSystem>>
    where
        P: AsRef<Path>,
    {
        if let Some(fs_id) = self.fs_info.iter().find_map(|(fs_id, fs_info)| {
            (fs_info.mount_point.as_ref() == mount_point.as_ref()).then_some(*fs_id)
        }) {
            self.fs_info
                .get_mut(&fs_id)
                .map(|info| &mut info.fs_instance)
        } else {
            None
        }
    }
    pub fn read(&mut self, fd: &mut VfsFile, buf: &mut [u8]) -> Result<u64, FsError> {
        let fs_info = self.fs_info.get_mut(&fd.fs_id).unwrap();
        let size = fs_info.fs_instance.read(fd.inode, buf, fd.offset)?;

        fd.offset += size;
        Ok(size)
    }
    pub fn write(&mut self, fd: &mut VfsFile, buf: &[u8]) -> Result<u64, FsError> {
        let fs_info = self.fs_info.get_mut(&fd.fs_id).unwrap();
        let size = fs_info.fs_instance.write(fd.inode, buf, fd.offset)?;

        fd.offset += size;
        Ok(size)
    }
    pub fn close(&mut self, fd: VfsFile) -> Result<(), FsError> {
        self.fs_info.get_mut(&fd.fs_id).unwrap().opened_files -= 1;
        Ok(())
    }
    pub fn mkdir(&mut self, path: &Path) -> Result<(), VfsError> {
        let (fs_id, _fs_info) = self.find_mount_point(path).ok_or(VfsError::NotMounted)?;
        let fs_info = self.fs_info.get_mut(&fs_id).unwrap();
        let path_in_fs = path.strip_prefix(&fs_info.mount_point).unwrap();
        fs_info
            .fs_instance
            .mkdir(path_in_fs)
            .map_err(VfsError::FsError)?;
        Ok(())
    }
}

pub struct FileStat {
    /** For regular files, it's file size in bytes, for symbol link it's the string length of the target path,
     * for directories, char devices, block devices, etc., it may be equal to `0`. */
    pub size: u64,
    pub file_type: FileType,
    pub uid: u16,
    pub gid: u16,
    /** POSIX acl, aka 9 bits for owner rwx, group rwx, other rwx. */
    pub acl: u16,
    /** Access time in nano second. */
    pub atime: u64,
    /** Modify time in nano second. */
    pub mtime: u64,
    /** Create time in nano second. */
    pub ctime: u64,
}

#[derive(Debug)]
pub enum FileType {
    RegularFile,
    Directory,
    CharDev,
    BlockDev,
    SymbolLink,
}

pub trait FileSystem {
    /** Creates a regular file, and returns the inode number if success. */
    fn create(&mut self, path: &Path) -> Result<u64, FsError>;
    /** Opens a regular file, and returns the inode number if success. */
    fn open(&mut self, path: &Path) -> Result<u64, FsError>;
    /** Wites to file, returns written bytes if success. */
    fn write(&mut self, inode: u64, buf: &[u8], offset: u64) -> Result<u64, FsError>;
    /** Reads from file, returns read bytes if success. */
    fn read(&mut self, inode: u64, buf: &mut [u8], offset: u64) -> Result<u64, FsError>;
    /** Removes a file or empty directory. */
    fn remove(&mut self, path: &Path) -> Result<(), FsError>;
    /** Renames file or directory. */
    fn rename(&mut self, src: &Path, dst: &Path) -> Result<(), FsError>;
    /** Creates a directory, and returns the inode number if success. */
    fn mkdir(&mut self, path: &Path) -> Result<u64, FsError>;
    fn list_dir(&mut self, path: &Path) -> Result<Vec<String>, FsError>;
    fn stat(&self, inode: u64) -> Result<FileStat, FsError>;
    fn truncate(&mut self, inode: u64, new_size: u64) -> Result<(), FsError>;
    fn mknod(
        &mut self,
        _path: &Path,
        _file_type: FileType,
        _id: (usize, usize),
    ) -> Result<(), FsError> {
        Err(FsError::NotSupported)
    }
}
