#!/bin/sh
# Checks the released program against a drive the kernel itself reports as removable
# (an emulated USB stick from the scsi_debug module). Needs root, xvfb and x11-utils.
set -eu
program="$(realpath "$1")"
apt-get install -y --no-install-recommends "linux-modules-extra-$(uname -r)" >/dev/null 2>&1 || true
modprobe scsi_debug removable=1 dev_size_mb=64
sleep 3
device="$(lsblk -dno PATH,MODEL | awk '/scsi_debug/ {print $1; exit}')"
mkfs.ext4 -q -L TESTSTICK "$device"
mkdir -p "/media/Test Stick"
mount "$device" "/media/Test Stick"
export QT_QPA_PLATFORM=xcb
titles() { xvfb-run -a sh -c "timeout 6 '$program' & sleep 4; xwininfo -root -tree"; }
with="$(titles)"
echo "$with" | grep -q "Set Up DPLocker" || { echo "The stick wasn't found:"; echo "$with"; exit 1; }
umount "/media/Test Stick"
rmmod scsi_debug || true
without="$(titles)"
echo "$without" | grep -q "Set Up DPLocker" && { echo "Opened without a USB drive"; exit 1; }
echo "$without" | grep -q '"DPLocker"' || { echo "No message without a USB drive:"; echo "$without"; exit 1; }
echo "Found the removable drive, and asked for one when it was gone."
