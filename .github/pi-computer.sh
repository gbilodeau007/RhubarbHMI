# A whole virtual ARM computer that starts a Raspberry Pi OS image from power-on, with a screen
# that is higher than wide, as the Raspberry Pi Touch Display 2. For try-pi.sh.
#
#   power_on IMAGE KERNEL INITRD SERIAL-LOG   the runtime's port 8080 appears at 127.0.0.1:18080
#   picture FILE.png                          what the screen shows
#   power_cut                                 as pulling the plug
qmp=/tmp/pi-computer.qmp
computer=""

power_on() {
    # The processor of a Raspberry Pi 4, emulated unless this computer may run it directly
    accel="-accel tcg,thread=multi -cpu cortex-a72"
    if [ "$(uname -m)" = aarch64 ] && [ -w /dev/kvm ]; then accel="-accel kvm -cpu host"; fi
    echo "Computer: $accel"
    rm -f "$qmp"
    # shellcheck disable=SC2086
    qemu-system-aarch64 -M virt $accel -smp 4 -m 3072 -kernel "$2" -initrd "$3" \
        -append "root=/dev/vda2 rw rootwait net.ifnames=0 console=ttyAMA0 console=tty1" \
        -drive "file=$1,format=raw,if=none,id=card" -device virtio-blk-pci,drive=card \
        -device virtio-gpu-pci,xres=720,yres=1280 -device virtio-multitouch-pci -device virtio-rng-pci \
        -nic user,model=virtio-net-pci,hostfwd=tcp:127.0.0.1:18080-:8080 \
        -display none -serial "file:$4" -monitor none -qmp "unix:$qmp,server=on,wait=off" &
    computer=$!
    sleep 3
    kill -0 "$computer"
}

picture() {
    rm -f "$1"
    python3 - "$qmp" "$(realpath -m "$1")" <<'P'
import json, socket, sys
s = socket.socket(socket.AF_UNIX)
s.settimeout(60)
s.connect(sys.argv[1])
f = s.makefile("rw")
f.readline()
for c in ({"execute": "qmp_capabilities"}, {"execute": "screendump", "arguments": {"filename": sys.argv[2], "format": "png"}}):
    f.write(json.dumps(c) + "\n")
    f.flush()
    while True:
        a = json.loads(f.readline())
        if "error" in a:
            sys.exit(a["error"]["desc"])
        if "return" in a:
            break
P
}

power_cut() {
    [ -n "$computer" ] || return 0
    kill -9 "$computer" 2>/dev/null || true
    wait "$computer" 2>/dev/null || true
    computer=""
}
