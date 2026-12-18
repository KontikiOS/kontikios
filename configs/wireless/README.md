# Minimal Debian 13 (Trixie) Wireless Integration Configs

Lightweight configuration templates for WCN3990 Wi-Fi and Bluetooth on
Kon-Tiki 2 (`Debian 13 ARM64`). Designed to avoid heavy desktop networking
stacks (`NetworkManager`, `ModemManager`, `PulseAudio`) and preserve USB NCM
(`192.168.249.2`) as an independent recovery/development interface.

## Layout

- `bin/kontikios-qrtr-diag-sink`: Minimal Perl (`perl-base`) AP DIAG over QRTR sink (`0x1001:0,2,4`) preventing MPSS `Task starvation: diag` watchdog crashes on mainline kernels.
- `bin/kontikios-wireless-mac`: Preserves valid factory global unicast MACs (`addr_assign_type == 0` / OTP BT address) and otherwise derives deterministic unique locally-administered MACs (`wlan0`, `hci0`) via SHA-256 over `/sys/devices/soc0/serial_number` (fallback `/etc/machine-id`).
- `bin/kontikios-wireless-ctl`: Ordered bring-up/teardown (`up|down|status`) automating BT `hci_uart_qca` init/rebind, MPSS start, QRTR service `69` wait, `ath10k_snoc` probe/rebind, unique MAC assignment, and clean `rfkill`/`unbind`/`remoteproc` stop.
- `iwd/main.conf`: Primary Wi-Fi daemon configuration (`iwd`, WPA2/WPA3-SAE,
  `PowerSave=true`, `EnableNetworkConfiguration=false` so `systemd-networkd`
  owns DHCP/routes uniformly). Requires `CONFIG_CRYPTO_DES=y` (`ecb(des)`,
  `cbc(des3_ede)`) for `iwd` startup cipher self-test.
- `wpa_supplicant/wpa_supplicant-wlan0.conf.example`: Hardware-verified fallback supplicant template (`VERIFIED_DEVICE` on Run 2 `eb9d6c29...`); uses userspace OpenSSL without `AF_ALG` DES requirements.
- `systemd-networkd/25-wlan0.network`: Minimal DHCPv4 + IPv6 SLAAC + DNS client
  for `wlan0` (higher route metric than USB NCM so USB dev SSH stays preferred
  when tethered). Mask `/etc/systemd/system/rmtfs.service` before enabling `rmtfs-ro.service`, and verify `/etc/resolv.conf` points to `systemd-resolved` (`/run/systemd/resolve/stub-resolv.conf`) if `resolvectl` DNS is enabled.
- `systemd-resolved/resolved.conf.d/10-kontikios-dns.conf`: Lightweight DNS
  stub/forwarding policy without LLMNR/mDNS multicast wakeups.
- `ssh/sshd_config.d/20-kontikios-wireless.conf`: Key-only SSH hardening
  preserving access across both USB NCM and Wi-Fi.
- `bluetooth/main.conf`: Minimal BlueZ configuration (`AutoEnable=false` to
  avoid idle battery drain until the user enables Bluetooth).
- `udev/90-wcn3990-pm.rules`: Enables `802.11` power-save (`iw set power_save on`)
  when `wlan*` registers.
- `systemd/system/rmtfs-ro.service`: RAM-backed `/run/rmtfs` (`rmtfs -o /run/rmtfs -s`)
  preparing empty `modem_fs1`/`modem_fs2`/`modem_fsg`/`modem_fsc` images so MPSS never touches eMMC partitions.
- `systemd/system/tqftpserv.service.d/10-kontikios.conf`: Ensures `/tmp/tqftpserv` is a directory and orders `tqftpserv` before radio bring-up.
- `systemd/system/kontikios-qrtr-diag-sink.service`: Runs `kontikios-qrtr-diag-sink` before `kontikios-wireless-radio.service`.
- `systemd/system/kontikios-wireless-radio.service`: Runs `kontikios-wireless-ctl up` on start and `kontikios-wireless-ctl down` on stop/shutdown.
- `modprobe.d/ath10k-kontiki2.conf`: Blacklists `ath10k_snoc` and `hci_uart` during early udev on modular kernels so `kontikios-wireless-ctl up` loads them in order once QRTR/firmware are ready; optional debug options.
