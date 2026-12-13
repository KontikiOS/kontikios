# Kon-Tiki 2 — Wireless Hardware Map (Wi-Fi & Bluetooth)

> [!IMPORTANT]
> **Evidence Discipline:**
> - **`VERIFIED_DEVICE`**: Observed directly on stock Android (`Kon_Tiki2`, build `13752`, kernel `4.4.194-perf`, UID 2000) in [`hw-discovery`](../../../hw-discovery).
> - **`VERIFIED_SOURCE`**: Verified directly in offline static inspection of the allowlisted stock boot DTB (`konos-stock-boot-dtb.dts`), stock `4.4.194` IKCONFIG (`konos-stock-kernel.Image`), official `13752` OTA `vendor.img`, and Linux `6.12.0` / GlassineOS `7.3.0` kernel sources.
> - **`COMMUNITY_REPORTED`**: Reported by sibling SDM636/SDM660 mainline projects (GlassineOS Note Air, Sony Xperia Nile/Ganges, Asus X00TD, Xiaomi Lavender).
> - **`INFERRED` / `UNKNOWN`**: Clearly labeled where physical mainline runtime execution has not yet been performed.

---

## 1. Wireless Silicon Identification

| Component | Stock / Source Finding | Confidence |
|---|---|---|
| **Combo SoC / Radio Family** | Qualcomm **WCN3990** ("Cherokee") integrated WLAN + Bluetooth RF/baseband | `VERIFIED_SOURCE` (`vendor/build.prop`: `vendor.qcom.bluetooth.soc=cherokee`; stock DTB `bt_wcn3990` `"qca,wcn3990"`; `slim@15240000/wcn3990`; `qca_cld3_wlan.ko` `WCN3990_V1`/`WCN3990_V2`/`WCN3990_V2.1`) |
| **WCN3990 Silicon Revision** | `WCN3990_V2.x` (`crbtfw21.tlv` / `crbtfw32.tlv` supported by stock BT HAL) | `UNKNOWN` exact die stepping (`V1`/`V2.0`/`V2.1`/`V3.2`) until runtime `qca_read_soc_version()` / `WLFW_CAP_RESP_V01` on device |
| **Wi-Fi Host Bus** | **SNOC** (`qcom,icnss@18800000` -> `ath10k_snoc`, NOT PCIe, NOT SDIO) | `VERIFIED_DEVICE` (`wlan0 -> icnss`; no SDIO/PCIe WLAN devices) + `VERIFIED_SOURCE` (stock DTB `qcom,icnss@18800000`) |
| **Bluetooth HCI Transport** | **4-wire HSUART** (`uart@c1af000` / `blsp2_uart1`, stock `/dev/ttyHS0`, TLMM `GPIO 16–19`, `3.2 Mbps` + Qualcomm IBS) | `VERIFIED_SOURCE` (`android.hardware.bluetooth@1.0-impl-qti.so` opens `/dev/ttyHS0` with `IbsHandler`; stock DTB enables `uart@c1af000` `status="ok"` while `c16f000`/`c170000`/`c1b0000` are disabled) |
| **BT / FM Audio Transport** | **SLIMbus** (`slim@15240000`, `qcom,btfmslim_slave` at elemental addr `[00 01 20 02 17 02]`) | `VERIFIED_SOURCE` (stock DTB + `CONFIG_BTFM_SLIM_WCN3990=y`; used for ADSP/LPASS SCO/FM audio, **not** HCI control/data) |

> [!NOTE]
> The presence of `CONFIG_BTFM_SLIM_WCN3990=y` and `slim@15240000/wcn3990` in stock artifacts initially caused ambiguity in M0 notes. Static disassembly/strings of stock `android.hardware.bluetooth@1.0-impl-qti.so` paired with the stock DTB's single enabled HSUART (`uart@c1af000`, `blsp2_uart1`) resolves this: **Bluetooth HCI runs over 4-wire UART (`blsp2_uart1`)**, while SLIMbus carries optional SCO/FM audio.

---

## 2. Wi-Fi SoC Attachment (`qcom,icnss@18800000` -> `wifi@18800000`)

### 2.1 MMIO, Interrupts, SMMU, and Clocks

| Resource | Kon-Tiki 2 Stock DTB (`konos-stock-boot-dtb.dts`) | Mainline Linux `6.12.0` (`sdm630.dtsi` + patch `0002`) | Verification |
|---|---|---|---|
| **MMIO Base** | `0x18800000` length `0x800000` (`membase`) | `reg = <0x18800000 0x800000>; reg-names = "membase";` | `VERIFIED_SOURCE` |
| **SMMU / IOMMU** | `arm,smmu-anoc2@16c0000` SIDs `0x1a00`, `0x1a01` (`qcom,smmu-s1-bypass`) | `iommus = <&anoc2_smmu 0x1a00>, <&anoc2_smmu 0x1a01>;` | `VERIFIED_SOURCE` |
| **Copy Engine IRQs (12)** | GIC_SPI `0x19d..0x1a2` (`413..418`), `0x1a4..0x1a9` (`420..425`) | `GIC_SPI 413..418, 420..425 IRQ_TYPE_LEVEL_HIGH` (CE0..CE11; `419` skipped) | `VERIFIED_SOURCE` |
| **RF Clock** | `clocks = <&rpmcc 0x14>; clock-names = "cxo_ref_clk_pin";` | `clocks = <&rpmcc RPM_SMD_RF_CLK1_PIN>; clock-names = "cxo_ref_clk_pin";` | `VERIFIED_SOURCE` |
| **MSA Fixed Region** | `wlan_msa_guard@85600000` (`1 MiB`), `wlan_msa_mem@85700000` (`1 MiB`) | `wlan_msa_guard@85600000` (`1 MiB`), `wlan_msa_mem@85700000` (`1 MiB`) | `VERIFIED_SOURCE` |
| **TLMM GPIOs** | None (0 TLMM GPIOs on `qcom,icnss@18800000`) | None (unaffected by `gpio-reserved-ranges = <0 114>`) | `VERIFIED_SOURCE` |

### 2.2 Qualcomm IPC & Subsystem Dependencies

On SDM636, the WCN3990 WLAN firmware runs as a protection domain (`msm/modem/wlan_pd`, instance `180`) hosted inside the **Modem DSP (`remoteproc_mss`)**:

| Subsystem / Mechanism | Stock Kon-Tiki 2 DTB / Kernel | Mainline Linux `6.12.0` | Notes |
|---|---|---|---|
| **Modem Remoteproc** | `qcom,mss@4080000` (`qcom,pil-q6v55-mss`), `mba_region@94800000` (`2 MiB`), `modem_fw_region@8ac00000` (`126 MiB`) | `remoteproc_mss: remoteproc@4080000` (`qcom,sdm660-mss-pil`), `mba_region`, `mpss_region`, `GIC_SPI 448` | `rproc->auto_boot = false` in `qcom_q6v5_mss.c:2001`; userspace/systemd must write `start` to `state` |
| **SSR / Crash Notifier** | `qcom,smp2pgpio-ssr-smp2p-1-{in,out}` | `modem_smp2p_in` / `modem_smp2p_out` (`qcom,smem = <435>, <428>`, `GIC_SPI 451`, `apcs_glb 14`) | `ath10k_snoc` registers `qcom_register_ssr_notifier("mpss", ...)` |
| **GLINK / IPC Router / QRTR** | `qcom,ipc_router_modem_xprt` (`IPCRTR` over SMEM GLINK) | `remoteproc_mss/glink-edge` (`GIC_SPI 452`, `apcs_glb 15`) + `QRTR` + `QRTR_SMD` | In-kernel `qrtr_ns_init()` runs in `net/qrtr/ns.c` (no userspace `qrtr-ns` needed) |
| **QMI (`WLFW_SERVICE_ID_V01`)** | `icnss` + `cnss-daemon` (`libqmi` / `libqrtr`) | Kernel `ath10k/qmi.c` (`qmi_helpers`) | Mainline `qmi.c` handles MSA permissions, BDF download, and FW ready directly |
| **Protection Domain Mapper** | Userspace `/vendor/bin/pd-mapper` | In-kernel `CONFIG_QCOM_PD_MAPPER` (`drivers/soc/qcom/qcom_pd_mapper.c`) | **Backport required on 6.12.0:** `qcom,sdm636` / `qcom,sdm630` missing in `6.12.0` (`patch 0001`) |
| **RMTFS** | Userspace `/vendor/bin/rmt_storage` | `rmtfs_mem@85e00000` (`2 MiB`, `qcom,client-id = <1>`, `QCOM_SCM_VMID_MSS_MSA`) + userspace `rmtfs` | Use RAM-backed/read-only `rmtfs` (`-r /run/rmtfs`) to keep eMMC unmodified |

---

## 3. Bluetooth SoC Attachment (`blsp2_uart1` -> `qcom,wcn3990-bt`)

| Resource | Kon-Tiki 2 Stock DTB | Mainline Linux `6.12.0` (`sdm630.dtsi` + board DTS) | Verification |
|---|---|---|---|
| **UART Controller** | `uart@c1af000` (`qcom,msm-hsuart-v14`, `buart3`, `status="ok"`) | `blsp2_uart1: serial@c1af000` (`qcom,msm-uartdm-v1.4`, `GIC_SPI 113`) | `VERIFIED_SOURCE` |
| **BAM DMA** | `reg = <0xc184000 0x1f000>`, pipes TX `0`, RX `1` | `dmas = <&blsp2_dma 0>, <&blsp2_dma 1>;` (`CONFIG_QCOM_BAM_DMA=y`) | `VERIFIED_SOURCE` |
| **UART Clocks** | `gcc` `0x37` (`APPS`), `0x2e` (`BLSP2_AHB`) | `GCC_BLSP2_UART1_APPS_CLK`, `GCC_BLSP2_AHB_CLK` | `VERIFIED_SOURCE` |
| **Pin Multiplexing** | `blsp2_uart1` (`blsp_uart5` on `gpio16` TX, `gpio17` RX, `gpio18` CTS, `gpio19` RFR, `2 mA`) | `blsp2_uart1_default` / `blsp2_uart1_sleep` (`gpio16..19` in `CENTER` tile) | `VERIFIED_SOURCE` |
| **TLMM Mask Compatibility** | No `gpiod_get()` calls in `msm_serial` or `hci_qca` for WCN3990 | `pinctrl-msm` uses `msm_pinconf_ops` (unaffected by `gpio-reserved-ranges = <0 114>`) | `VERIFIED_SOURCE` |
| **Baud & Sleep Protocol** | `3.2 Mbps` + Qualcomm In-Band Sleep (`IbsHandler` in BT HAL) | `max-speed = <3200000>;` + `CONFIG_BT_HCIUART_QCA=y` (IBS built-in) | `VERIFIED_SOURCE` |
| **Power-On Pulse** | Hardware Tx-pin pulse at `115200` bps (`0xfd` / `0xfc`) | `hci_qca.c` sends `QCA_WCN3990_POWERON_PULSE` / `POWEROFF_PULSE` with flow control off | `VERIFIED_SOURCE` |

> [!WARNING]
> **Keep `CONFIG_SERIAL_MSM_CONSOLE` disabled (`# CONFIG_SERIAL_MSM_CONSOLE is not set`):** ABL appends `console=ttyMSM0,115200,n8` / `earlycon=msm_serial_dm,0xc170000` to `bootargs`. In M2 testing, `CONFIG_SERIAL_MSM_CONSOLE=y` risked early UART2 clock hangs while `blsp1_uart2` (`0xc170000`) is disabled. Enabling `CONFIG_SERIAL_MSM=y` with `CONFIG_SERIAL_MSM_CONSOLE=n` drives `blsp2_uart1` for Bluetooth without enabling the UART2 console.

---

## 4. Power Rails, Regulators, and Shared Display Coupling

### 4.1 WCN3990 Power Rails (PM660 + PM660L RPM-SMD)

| Regulator | Parent | Stock DTB Range & Consumer | Mainline DT Node & Supplies |
|---|---|---|---|
| **`pm660_s5`** | `vph_pwr` | `1.224–1.350 V` (parent of `l1/l6/l7`) | `vreg_s5a_1p35` (`1224000–1350000 uV`, `allow-set-load`) |
| **`pm660_l5`** | `pm660l_s2` (`1.05 V`) | `0.525–0.950 V`; `icnss` `vdd-0.8-cx-mx` requests `0.848 V` (`0xcf080`) | `vreg_l5a_0p848` (`848000 uV`) -> `wifi` `vdd-0.8-cx-mx-supply` |
| **`pm660_l6`** | `pm660_s5` | `1.200–1.370 V` -> `icnss` `vdd-1.3-rfa`, `bt_wcn3990` `vdd-pa` (`1.304–1.370 V`), **and `mdss_dsi0` `vdda-1p2`** | `vreg_l6a_1p3` (`1200000–1370000 uV`, `allow-set-load`) -> `wifi` `vdd-1.3-rfa`, `bt` `vddrf` (`300 mA`) |
| **`pm660_l9`** | `pm660_s4` (`2.04 V`) | `1.750–1.900 V` -> `icnss` `vdd-1.8-xo`, `bt_wcn3990` `vdd-core` (`1.800–1.900 V`) | `vreg_l9a_1p8` (`1750000–1900000 uV`, `allow-set-load`) -> `wifi` `vdd-1.8-xo`, `bt` `vddxo` (`80 mA`) |
| **`pm660_l13`** | `pm660_s4` (`2.04 V`) | `1.780–1.950 V` (LPDDR4 always-on; `bt_wcn3990` uses 1.8 V IO) | `vreg_l13a_1p8` (`1780000–1950000 uV`, `boot-on`, `always-on`, `allow-set-load`) -> `bt` `vddio` (`15 mA`) |
| **`pm660_l19`** | `pm660l_bob` (`3.3–3.6 V`) | `3.200–3.400 V` -> `icnss` `vdd-3.3-ch0`, `bt_wcn3990` `vdd-ldo` (`3.312–3.400 V`) | `vreg_l19a_3p3` (`3312000–3400000 uV`, `allow-set-load`) -> `wifi` `vdd-3.3-ch0`, `bt` `vddch0` (`450 mA`) |
| **`pm660l_bob`** | `vph_pwr` | `3.300–3.600 V` (`bob_pin1` on `bt_chip_pwd`, parent of `l19`, `l4`, `l7`, `hall_vdd`) | `vreg_bob` (`3300000–3600000 uV`, `always-on`) |

> [!CAUTION]
> **Critical Cross-Subsystem Finding (`pm660_l6` / `pm660_s5` Shared with MDSS DSI0):**
> In `konos-stock-boot-dtb.dts` (line `12032`), `qcom,mdss_dsi@0` specifies `vdda-1p2-supply = <0x1cf>` (`pm660_l6`), which is the **exact same LDO** supplying WCN3990 `vdd-1.3-rfa` and Bluetooth `vddrf`, all fed by `pm660_s5`.
> In GlassineOS Note Air testing (`COMMUNITY_REPORTED`), turning off Wi-Fi/BT while DSI0 was active caused `s5a` to sag from `1.328 V` to `1.296 V` and killed the DSI PLL lock. When display and wireless are later combined in a unified Kon-Tiki 2 DTS, coordinate `vreg_s5a_1p35` (`regulator-min-microvolt = <1328000>`) and `vdda-supply = <&vreg_l6a_1p3>` with the display pipeline team.

### 4.2 Power Domains and Clocks Summary

- **Remoteproc MSS (`remoteproc@4080000`)**: `power-domains = <&rpmpd SDM660_VDDCX>, <&rpmpd SDM660_VDDMX>` (`CONFIG_QCOM_RPMPD=y`); clocks `GCC_MSS_CFG_AHB_CLK`, `GCC_BIMC_MSS_Q6_AXI_CLK`, `GCC_BOOT_ROM_AHB_CLK`, `GPLL0_OUT_MSSCC`, `GCC_MSS_SNOC_AXI_CLK`, `GCC_MSS_MNOC_BIMC_AXI_CLK`, `RPM_SMD_QDSS_CLK`, `RPM_SMD_XO_CLK_SRC`; reset `GCC_MSS_RESTART`.
- **Wi-Fi (`wifi@18800000`)**: `RPM_SMD_RF_CLK1_PIN` (`cxo_ref_clk_pin`; `qdss` clock optional in `ath10k/snoc.c`).
- **Bluetooth (`blsp2_uart1` + `wcn3990-bt`)**: `GCC_BLSP2_UART1_APPS_CLK`, `GCC_BLSP2_AHB_CLK`.
