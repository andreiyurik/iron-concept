---
status: exploration
type: spec
depends-on: [architecture, testing]
---

# PLC Runtime (Long-Term Exploration)

> **Status: exploration.** Nothing here is promised. PLC logic in Structured
> Text is part of the project since the owner's decision of 2026-12-22, and is
> checked and simulated off the hardware: [plc-logic.md](plc-logic.md). This
> document is only about the question that decision leaves open: whether IRON
> should ever ship what executes that logic on a machine. Until then it runs on
> CODESYS, TwinCAT, or an open runtime, see
> [ADR 0007](../decisions/0007-codesys-today-iron-plc-later.md).

## The opportunity

The PLC runtime layer — what executes IEC 61131-3 programs and directly
controls machines — is owned by CODESYS, Siemens, and Rockwell. CODESYS, the
de-facto "independent" runtime, is closed source, written in C, licensed
per device (~€200–500), with binary project files Git cannot diff.

An open runtime would not start from nothing. IronPLC (MIT) and truST (MIT or
Apache-2.0) already execute Structured Text in Rust, and
`PLC-lang/rusty` (LGPL-3.0) compiles it to native code through LLVM; the
comparison is in
[ADR 0053](../decisions/0053-plc-logic-in-structured-text.md). The first
question is therefore which of them to support, not how to write another.

## The honest hard problems

Compiling Structured Text is the *easy* part. These are the reasons no open
runtime has displaced CODESYS, in order of difficulty:

1. **Online change.** Modifying a running program without stopping the process
   — pointer fixups, state migration, bumpless transfer, all mid-scan-cycle.
   This is *the* feature plants pay CODESYS and Siemens for, and any serious
   attempt must design for it from day one. truST documents one; it has not
   been evaluated here.
2. **Fieldbus I/O stacks.** A runtime without I/O is a calculator. EtherCAT
   has an open path (`ethercrab` in Rust); PROFINET and EtherNet/IP stacks are
   commercially licensed or enormous reverse-engineering efforts. Realistic
   initial scope: EtherCAT + Modbus only.
3. **Online monitoring and debugging.** Engineers expect to watch live
   variable values inside running logic, force I/O, set breakpoints in a scan
   cycle. Table stakes for adoption, large surface area.
4. **Determinism.** Linux PREEMPT_RT achieves ~<1ms jitter on commodity
   hardware — sufficient for the vast majority of process control, not for
   motion control. Scope honestly: process automation, not robotics.
5. **Certification.** IEC 61131-3 conformance, and for anything
   safety-adjacent IEC 61508 — a multi-year, capital-intensive path. Not
   attempted until the runtime has years of non-critical production history.

## Prior art

OpenPLC (GPL-3.0) proved demand for an open runtime. Its niche is education
and research; it lacks the determinism story and the online-change path for
production plants.

## What would reopen this

Evidence, not a phase number: engineers who use [plc-logic.md](plc-logic.md)
on real projects and are blocked by the runtime they have to deploy to, and
one of the open runtimes above proven on hardware in non-critical service.
