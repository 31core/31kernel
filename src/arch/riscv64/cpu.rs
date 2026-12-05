const MEDELEG_ILLEGAL_INS: u64 = 1 << 2;
const MEDELEG_ECALL_U: u64 = 1 << 8;

/**
 * Wrapping for RISC-V 64 assembly instructions
 */
pub mod asm_wrap {
    use core::arch::asm;

    #[inline(always)]
    pub unsafe fn mie_r() -> u64 {
        let mut mie: u64;
        unsafe { asm!("csrr {}, mie", out(reg) mie) };
        mie
    }

    #[inline(always)]
    pub unsafe fn mie_w(mie: u64) {
        unsafe { asm!("csrw mie, {}", in(reg) mie) };
    }

    #[inline(always)]
    pub unsafe fn sie_r() -> u64 {
        let mut sie: u64;
        unsafe { asm!("csrr {}, sie", out(reg) sie) };
        sie
    }

    #[inline(always)]
    pub unsafe fn sie_w(sie: u64) {
        unsafe { asm!("csrw sie, {}", in(reg) sie) };
    }

    #[inline(always)]
    pub unsafe fn sstatus_r() -> u64 {
        let mut sstatus: u64;
        unsafe { asm!("csrr {}, sstatus", out(reg) sstatus) };
        sstatus
    }

    #[inline(always)]
    pub unsafe fn sstatus_w(sstatus: u64) {
        unsafe { asm!("csrw sstatus, {}", in(reg) sstatus) };
    }

    #[inline(always)]
    pub unsafe fn mepc_r() -> u64 {
        let mut mepc: u64;
        unsafe { asm!("csrr {}, mepc", out(reg) mepc) };
        mepc
    }

    #[inline(always)]
    pub unsafe fn mepc_w(mepc: u64) {
        unsafe { asm!("csrw mepc, {}", in(reg) mepc) };
    }

    #[inline(always)]
    pub unsafe fn sepc_r() -> u64 {
        let mut sepc: u64;
        unsafe { asm!("csrr {}, sepc", out(reg) sepc) };
        sepc
    }

    #[inline(always)]
    pub unsafe fn sepc_w(sepc: u64) {
        unsafe {
            asm!("csrw sepc, {}", in(reg) sepc);
        };
    }

    #[inline(always)]
    pub unsafe fn mtvec_r() -> u64 {
        let mut mtvec: u64;
        unsafe { asm!("csrr {}, mtvec", out(reg) mtvec) };
        mtvec
    }

    #[inline(always)]
    pub unsafe fn mtvec_w(mtvec: u64) {
        unsafe { asm!("csrw mtvec, {}", in(reg) mtvec) };
    }
}

unsafe extern "C" {
    fn mtrap();
    fn trap_switch_to_s_level();
}

pub unsafe fn cpu_init() {
    #[cfg(feature = "riscv_m_mode")]
    unsafe {
        use core::arch::asm;

        asm!("csrw mideleg, {}", in(reg) 0xffff);
        let medeleg = MEDELEG_ILLEGAL_INS | MEDELEG_ECALL_U;
        asm!("csrw medeleg, {}", in(reg) medeleg);
    }
}

#[cfg(feature = "riscv_m_mode")]
pub unsafe fn switch_to_s_level() {
    use asm_wrap::*;
    use core::arch::asm;

    unsafe {
        mtvec_w(trap_switch_to_s_level as *const () as u64);
        asm!("mv t0, {}", in(reg) mtrap as *const () as u64);
        asm!("ecall");
    }
}

#[derive(Default, Clone)]
#[repr(C)]
pub struct Context {
    pub x: [u64; 31],
    pub epc: u64,
}
