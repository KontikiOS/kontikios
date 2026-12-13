# Minimal Debian 13 (Trixie) Wireless Integration Configs

Lightweight configuration templates for WCN3990 Wi-Fi and Bluetooth on
Kon-Tiki 2 (`Debian 13 ARM64`). Designed to avoid heavy desktop networking
stacks (`NetworkManager`, `ModemManager`, `PulseAudio`) and preserve USB NCM
(`192.168.249.2`) as an independent recovery/development interface.

## Layout

- `iwd/main.conf`: Primary Wi-Fi daemon configuration (`iwd`, WPA2/WPA3-SAE,
  `PowerSave=true`, `EnableNetworkConfiguration=false` so `systemd-networkd`
  owns DHCP/routes uniformly).
- `systemd-networkd/25-wlan0.network`: Minimal DHCPv4 + IPv6 SLAAC + DNS client
  for `wlan0` (higher route metric than USB NCM so USB dev SSH stays preferred
  when tethered).
- `systemd-resolved/resolved.conf.d/10-kontikios-dns.conf`: Lightweight DNS
  stub/forwarding policy without LLMNR/mDNS multicast wakeups.
- `ssh/sshd_config.d/20-kontikios-wireless.conf`: Key-only SSH hardening
  preserving access across both USB NCM and Wi-Fi.
- `bluetooth/main.conf`: Minimal BlueZ configuration (`AutoEnable=false` to
  avoid idle battery drain until the user enables Bluetooth).
- `udev/90-wcn3990-pm.rules`: Enables `802.11` power-save (`iw set power_save on`)
  when `wlan*` registers.
- `systemd/system/kontikios-modem-rproc.service`: Starts `4080000.remoteproc`
  after local firmware is mounted (since `qcom_q6v5_mss` sets `auto_boot=false`).
- `systemd/system/rmtfs-ro.service.example`: Safety-first read-only / RAM-backed
  `rmtfs` template (prohibits writes to eMMC `modemst*`/`fsg`/`fsc`).
- `modprobe.d/ath10k-kontiki2.conf`: Optional module options for debug/bring-up.
