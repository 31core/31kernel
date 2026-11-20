/*!
 * An mcache allocator for small objects allocation.
 */

use crate::page::{PAGE_BITS, PAGE_SIZE};
use crate::page::{alloc_pages, buddy_allocator::ceil_to_power_2, free_pages};
use core::{
    alloc::{GlobalAlloc, Layout},
    mem::size_of,
    ptr::NonNull,
};
use spinlock::Spinlock;

const SLOT_NUM: usize = 1024;
const SIZE_CLASS_COUNT: usize = 14;

fn first_mgr(current: &CacheManager) -> &CacheManager {
    let mut mgr = current;
    while let Some(prev) = mgr.prev {
        mgr = unsafe { prev.as_ref() };
    }
    mgr
}

fn first_mgr_mut(current: &mut CacheManager) -> &mut CacheManager {
    let mut mgr = current;
    while let Some(mut prev) = mgr.prev {
        mgr = unsafe { prev.as_mut() };
    }
    mgr
}

/**
 * Check if a size of object can be allocated with a cache and get the cache size if so.
 *
 * Returns `None` if the size is too large for cache allocation,
 * and otherwise `Some(((cell_size, cell_count), idx))`,
 * where `cell_size` is the size of each cell in the cache,
 * `cell_count` is the number of cells in each cache,
 * and `idx` is the index of the cache class.
 */
fn size_to_class(size: usize) -> Option<((usize, usize), usize)> {
    const KB: usize = 1024;
    const CACHE_SIZE: [(usize, usize); SIZE_CLASS_COUNT] = [
        (64, 1024),
        (128, 512),
        (256, 256),
        (512, 128),
        (KB, 64),
        (2 * KB, 32),
        (4 * KB, 16),
        (8 * KB, 8),
        (16 * KB, 8),
        (32 * KB, 8),
        (64 * KB, 8),
        (128 * KB, 8),
        (256 * KB, 4),
        (512 * KB, 2),
    ];
    let idx = CACHE_SIZE
        .into_iter()
        .position(|(objsize, _)| objsize >= size);
    idx.map(|idx| (CACHE_SIZE[idx], idx))
}

fn calc_header_padding(align: usize) -> usize {
    let ptr_size = size_of::<*mut CacheManager>();
    let offset = ptr_size;
    (align - (offset % align)) % align
}

/**
 * A cache cell with the following structure.
 *
 * Allocated cell:
 * ```
 * +----------------------+---------+--------+
 * | CacheManager pointer | Padding | Object |
 * +----------------------+---------+--------+
 * ```
 * Where `len(pointer)` + `len(padding)` is equal to the alignment of object.
 *
 * Unallocated cell:
 * ```
 * +--------------+--------------+
 * | Next pointer | Unused space |
 * +--------------+--------------+
 * ```
 */
struct CacheCell {
    ptr: *mut u8,
}

impl CacheCell {
    fn object_ptr(&self, padding: usize) -> *mut u8 {
        unsafe { self.ptr.add(padding + size_of::<*mut CacheManager>()) }
    }
    /** Write cache manager pointer. */
    unsafe fn write_head(&self, mgr: *const CacheManager) {
        unsafe { (self.ptr as *mut *const CacheManager).write(mgr) };
    }
    unsafe fn read_next(&self) -> *mut u8 {
        unsafe { (self.ptr as *const *mut u8).read() }
    }
    unsafe fn write_next(&self, next: *mut u8) {
        unsafe { (self.ptr as *mut *mut u8).write(next) };
    }
}

/**
 * An allocator for certain fix-sized cells.
 *
 * On page layout:
 * ```
 * +--------+---------+--------+--------+-----+--------+
 * | Header | Padding | Cell 1 | Cell 2 | ... | Cell N |
 * +--------+---------+--------+--------+-----+--------+
 * ```
 *
 * Where `len(header)` + `len(padding)` is equal to multiple of cell size.
 */
struct CachePage {
    /** Address of the first page. */
    page_start: *mut u8,
    page_count: usize,
    /** Must be >= `usize`. */
    cell_size: usize,
    free_count: usize,
    used_count: usize,
    /** Address of the first cell. */
    free_list_head: *mut u8,
}

impl CachePage {
    /** Initialize cache on pages. */
    fn init(&mut self, offset: usize) {
        for i in 0..self.free_count - 1 {
            unsafe {
                let ptr = self.page_start.add((offset + i) * self.cell_size);
                let ptr_next = self.page_start.add((offset + i + 1) * self.cell_size);
                CacheCell { ptr }.write_next(ptr_next);
            }
        }

        unsafe {
            let ptr = self
                .page_start
                .add(self.page_count * PAGE_SIZE - self.cell_size);
            CacheCell { ptr }.write_next(core::ptr::null_mut());
        }
    }
    fn allocate(cell_size: usize, cell_count: usize) -> *mut Self {
        let page_count = ceil_to_power_2(cell_count * cell_size / PAGE_SIZE);
        let offset = size_of::<CachePage>().div_ceil(cell_size); // offest in n cells size
        let cache_addr = (PAGE_SIZE * alloc_pages(page_count)) as *mut CachePage;
        let mut cache = CachePage {
            page_start: cache_addr as *mut u8,
            page_count,
            cell_size,
            used_count: 0,
            free_count: page_count * PAGE_SIZE / cell_size - offset,
            free_list_head: unsafe { (cache_addr).byte_add(offset * cell_size) as *mut u8 },
        };
        cache.init(offset);

        unsafe { cache_addr.write(cache) };
        cache_addr
    }
    /** free object cache */
    fn deallocate(&self) {
        free_pages(self.page_start as usize >> PAGE_BITS, self.page_count);
    }
    fn alloc_obj(&mut self) -> Option<*mut u8> {
        if self.free_count == 0 {
            None
        } else {
            self.free_count -= 1;
            self.used_count += 1;

            let next_ptr = unsafe {
                CacheCell {
                    ptr: self.free_list_head,
                }
                .read_next()
            };
            let alloc_addr = self.free_list_head;
            self.free_list_head = next_ptr;
            Some(alloc_addr)
        }
    }
    fn free_obj(&mut self, ptr: *mut u8) {
        self.used_count -= 1;
        self.free_count += 1;

        unsafe { CacheCell { ptr }.write_next(self.free_list_head) };
        self.free_list_head = ptr;
    }
    /** Check if an cell is allocated by this cache. */
    fn in_range(&self, ptr: *const u8) -> bool {
        (ptr as usize) >= self.page_start as usize
            && (ptr as usize) < unsafe { self.page_start.add(self.page_count * PAGE_SIZE) } as usize
    }
}

pub struct CacheManager {
    /** Cache slots. */
    caches: [Option<NonNull<CachePage>>; SLOT_NUM],
    next: Option<NonNull<Self>>,
    prev: Option<NonNull<Self>>,
    /**
     * Next pointers of linked tables maintaining lists of `CacheManager`s with at least one
     * allocated but not full caches for `idx` cell size.
     */
    next_partial_free: [Option<NonNull<Self>>; SIZE_CLASS_COUNT],
    prev_partial_free: [Option<NonNull<Self>>; SIZE_CLASS_COUNT],
    partial_counts: [usize; SIZE_CLASS_COUNT],
    /** Next pointer of a linked table maintaining a list of `CacheManager`s with at least one free cache slots. */
    next_free: Option<NonNull<Self>>,
    prev_free: Option<NonNull<Self>>,
    /** Number of allocated cache slots. */
    used_slots: usize,
}

impl Default for CacheManager {
    fn default() -> Self {
        Self {
            caches: [None; SLOT_NUM],
            next: None,
            prev: None,
            next_partial_free: [None; SIZE_CLASS_COUNT],
            prev_partial_free: [None; SIZE_CLASS_COUNT],
            partial_counts: [0; SIZE_CLASS_COUNT],
            used_slots: 0,
            next_free: None,
            prev_free: None,
        }
    }
}

impl CacheManager {
    fn add_cache(&mut self, cache_ptr: *mut CachePage) {
        for cache in &mut self.caches {
            if cache.is_none() {
                *cache = NonNull::new(cache_ptr);
                self.used_slots += 1;
                break;
            }
        }
    }
    fn try_init_next(&mut self) {
        if self.next.is_none() {
            self.next = Some(NonNull::dangling()); // avoid recurssion
            let next = self.alloc(Layout::new::<Self>()) as *mut Self;
            self.next = NonNull::new(next);
            unsafe {
                next.write(Self {
                    prev: NonNull::new(self as *mut Self),
                    next_free: first_mgr(self).next_free,
                    ..Default::default()
                });
                (*next).insert_to_free_list();
            }
        }
    }
    fn is_slots_full(&self) -> bool {
        self.used_slots == SLOT_NUM
    }
    fn is_global_allocator(&self) -> bool {
        self.prev.is_none() // only the first allocator has null previous pointer
    }
    fn insert_to_free_list(&mut self) {
        let first_mgr = unsafe { first_mgr_mut(&mut *core::ptr::addr_of_mut!(*self)) };
        self.prev_free = None;
        self.next_free = first_mgr.next_free;
        first_mgr.next_free = NonNull::new(self as *mut Self);
    }
    fn remove_from_free_list(&mut self) {
        if let Some(prev) = &mut self.prev_free {
            unsafe {
                prev.as_mut().next_free = self.next_free;
            }
        }
        if let Some(next) = &mut self.next_free {
            unsafe {
                next.as_mut().next_free = self.prev_free;
            }
        }
        self.prev_free = None;
        self.next_free = None;
    }
    fn insert_to_partial_free_list(&mut self, idx: usize) {
        let first_mgr = unsafe { first_mgr_mut(&mut *core::ptr::addr_of_mut!(*self)) };
        self.next_partial_free[idx] = first_mgr.next_partial_free[idx];
        self.prev_partial_free[idx] = None;
        first_mgr.next_partial_free[idx] = NonNull::new(self as *mut Self);
    }
    fn remove_from_partial_free_list(&mut self, idx: usize) {
        if let Some(prev) = &mut self.prev_partial_free[idx] {
            unsafe {
                prev.as_mut().next_partial_free[idx] = self.next_partial_free[idx];
            }
        }
        if let Some(next) = &mut self.next_partial_free[idx] {
            unsafe {
                next.as_mut().next_partial_free[idx] = self.prev_partial_free[idx];
            }
        }
        self.prev_partial_free[idx] = None;
        self.next_partial_free[idx] = None;
    }
}

impl CacheManager {
    /** Allocate an object using a free cache. */
    fn cache_alloc(&mut self, cell_size: usize, idx: usize, padding: usize) -> Option<*mut u8> {
        if self.partial_counts[idx] == 0 {
            return None;
        }

        for mut cache in self.caches.into_iter().flatten() {
            let cache = unsafe { cache.as_mut() };
            if cache.cell_size == cell_size
                && let Some(ptr) = cache.alloc_obj()
            {
                if cache.free_count == 0 {
                    self.partial_counts[idx] -= 1;
                    /* delete current node from partial free list */
                    if self.partial_counts[idx] == 0 {
                        self.remove_from_partial_free_list(idx);
                    }
                }
                let obj = CacheCell { ptr };
                unsafe { obj.write_head(self as *mut Self) };
                return Some(obj.object_ptr(padding));
            }
        }

        None
    }
    /** Add a new cache and allocate an object. */
    fn new_cache_alloc(
        &mut self,
        cell_size: usize,
        cell_count: usize,
        idx: usize,
        padding: usize,
    ) -> *mut u8 {
        self.try_init_next();

        unsafe {
            let cache_addr = CachePage::allocate(cell_size, cell_count);
            let cache = &mut *cache_addr;
            let ptr = cache.alloc_obj().unwrap();

            /* insert current manager to partial free list */
            if !self.is_global_allocator() && self.partial_counts[idx] == 0 {
                self.insert_to_partial_free_list(idx);
            }

            self.add_cache(cache_addr);
            self.partial_counts[idx] += 1;

            /* delete current manager from free list */
            if self.is_slots_full() {
                self.remove_from_free_list();
            }

            let cell = CacheCell { ptr };
            cell.write_head(self as *mut Self);
            cell.object_ptr(padding)
        }
    }
    fn alloc(&mut self, layout: Layout) -> *mut u8 {
        unsafe {
            let padding = calc_header_padding(layout.align());
            let alloc_size = layout.size() + padding + size_of::<*mut Self>();
            /* allocate with cache manager */
            if let Some(((cell_size, cell_count), idx)) = size_to_class(alloc_size) {
                if let Some(ptr) = self.cache_alloc(cell_size, idx, padding) {
                    ptr
                } else if !self.is_slots_full() {
                    self.new_cache_alloc(cell_size, cell_count, idx, padding)
                } else {
                    if let Some(mut next) = self.next_partial_free[idx] {
                        next.as_mut().cache_alloc(cell_size, idx, padding).unwrap()
                    } else {
                        self.next_free
                            .unwrap()
                            .as_mut()
                            .new_cache_alloc(cell_size, cell_count, idx, padding)
                    }
                }
            }
            /* use buddy allocator for large object */
            else {
                (PAGE_SIZE * alloc_pages(layout.size().div_ceil(PAGE_SIZE))) as *mut u8
            }
        }
    }
    fn dealloc(&mut self, ptr: *mut u8, layout: Layout) {
        let padding = calc_header_padding(layout.align());
        let alloc_size = layout.size() + padding + size_of::<*mut Self>();

        unsafe {
            if let Some((_, idx)) = size_to_class(alloc_size) {
                let mgr_ptr = (ptr as *mut *mut Self)
                    .byte_sub(padding + size_of::<*mut Self>())
                    .read();
                let mgr = &mut *mgr_ptr;
                let is_global = mgr.is_global_allocator();

                for i in &mut mgr.caches {
                    if let Some(mut cache) = *i
                        && cache.as_ref().in_range(ptr)
                    {
                        /* object cache is full */
                        if cache.as_ref().free_count == 0 {
                            if !is_global && mgr.partial_counts[idx] == 0 {
                                (*mgr_ptr).insert_to_partial_free_list(idx);
                            }
                            mgr.partial_counts[idx] += 1;
                        }
                        let cell_ptr = ptr.sub(padding + size_of::<*mut Self>());
                        cache.as_mut().free_obj(cell_ptr);

                        /* object cache is empty */
                        if cache.as_ref().used_count == 0 {
                            cache.as_ref().deallocate();
                            *i = None;

                            /* insert the manager to free list */
                            if !is_global && mgr.is_slots_full() {
                                mgr.insert_to_free_list();
                            }
                            mgr.used_slots -= 1;
                            mgr.partial_counts[idx] -= 1;

                            /* remove from partial free list when partial_counts decreases to 0 */
                            if mgr.partial_counts[idx] == 0 {
                                mgr.remove_from_partial_free_list(idx);
                            }

                            /* free the manager */
                            if mgr.used_slots == 0
                                && let Some(prev) = &mut mgr.prev
                            {
                                prev.as_mut().next = mgr.next;
                                if let Some(next) = &mut mgr.next {
                                    next.as_mut().prev = mgr.prev;
                                }

                                mgr.remove_from_free_list();
                                self.dealloc(mgr_ptr as *mut u8, Layout::new::<Self>());
                            }
                        }

                        return;
                    }
                }
            } else {
                free_pages(ptr as usize >> PAGE_BITS, layout.size().div_ceil(PAGE_SIZE));
            }
        }
    }
}

#[global_allocator]
static mut GLOBAL_ALLOCATOR: GlobalAllocator = {
    GlobalAllocator {
        inner: Spinlock::new(CacheManager {
            caches: [None; SLOT_NUM],
            next: None,
            prev: None,
            next_partial_free: [None; SIZE_CLASS_COUNT],
            prev_partial_free: [None; SIZE_CLASS_COUNT],
            partial_counts: [0; SIZE_CLASS_COUNT],
            next_free: None,
            prev_free: None,
            used_slots: 0,
        }),
    }
};

#[repr(transparent)]
pub struct GlobalAllocator {
    inner: Spinlock<CacheManager>,
}

unsafe impl GlobalAlloc for GlobalAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        self.inner.lock().alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        self.inner.lock().dealloc(ptr, layout);
    }
}
