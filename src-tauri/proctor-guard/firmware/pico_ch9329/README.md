# Pico CH9329 bridge

This sketch turns a Raspberry Pi Pico into a CH9329-compatible keyboard
bridge. `proctor_guard::hid` talks the CH9329 serial protocol, and the Pico
forwards each report to the USB host as a real HID keyboard.

Use it when you do not have a CH9329 board, or when you want to change the
firmware.

## Build

1. Install the arduino-pico core:
   `https://arduino-pico.readthedocs.io/en/latest/install.html`.
2. Open `pico_ch9329.ino`.
3. Set **Tools > Board > Raspberry Pi Pico**.
4. Set **Tools > USB Stack > Adafruit TinyUSB**.
5. Set **Tools > CPU Speed > 120 MHz** (or the default).
6. Upload the sketch.

## Wire

| Pico | Host USB-serial |
| --- | --- |
| GP0 (UART0 TX) | RX |
| GP1 (UART0 RX) | TX |
| GND | GND |

Keep the Pico USB port for the target machine. The host machine uses the
USB-serial adapter, so the two sides stay isolated.

## Use

```
set OPENCLUELY_HID_PORT=COM5
```

Restart OpenCluely. Auto-type now sends each keystroke through the Pico, so
the low-level keyboard hook sees a hardware device and not `SendInput`.

A factory CH9329 runs at 9600 baud. The Pico sketch and the vendor boards use
115200. Set `OPENCLUELY_HID_BAUD=9600` when the board needs it.

Test the bridge first:

```
proctor-guard.exe hid-type --port COM5 "hello"
```

Characters outside the US HID keymap return an error. Use the normal
clipboard path for those.

## Protocol

| Bytes | Meaning |
| --- | --- |
| `57 AB 00` | CH9329 header |
| `02` | send keyboard data |
| `08` | data length |
| `mod 00 key1..key6` | 8-byte HID keyboard report |
| `sum` | low 8 bits of the sum of the bytes before it |

The sketch replies with `57 AB 00 82 00 sum`. The host does not wait for the
reply, so a missing reply only matters for diagnostics.
