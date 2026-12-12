/*
 * pico_ch9329: Raspberry Pi Pico as a CH9329-compatible USB keyboard bridge.
 *
 * The host side (proctor-guard) sends 14-byte CH9329 keyboard frames over
 * UART0. This sketch checks the frame, forwards the 8-byte HID report to the
 * USB host, and sends the 0x82 acknowledgement that a real CH9329 sends.
 *
 * Board:    Raspberry Pi Pico (arduino-pico core by Earle Philhower)
 * USB:      Tools > USB Stack > Adafruit TinyUSB
 * Wiring:   host USB-serial TX  -> GP1 (UART0 RX)
 *           host USB-serial RX  <- GP0 (UART0 TX)
 *           GND                 <-> GND
 * Baud:     115200 8N1
 *
 * Frame:    57 AB 00 02 08 <modifier> 00 <key1>..<key6> <sum>
 * Reply:    57 AB 00 82 00 <sum>
 *
 * The first key byte is a USB HID usage code on page 0x07, the same value the
 * host maps from each character. No SendInput call is involved, so the USB
 * host sees a plain hardware keyboard.
 */

#include <Adafruit_TinyUSB.h>

static Adafruit_USBD_HID usb_hid;

static uint8_t const desc_hid_report[] = { TUD_HID_REPORT_DESC_KEYBOARD() };

static uint8_t frame[14];
static uint8_t got = 0;
static uint8_t need = 5;

static uint8_t frame_sum(const uint8_t* data, size_t len) {
  uint8_t sum = 0;
  for (size_t i = 0; i < len; i++) {
    sum = (uint8_t)(sum + data[i]);
  }
  return sum;
}

static void send_report(const uint8_t* report) {
  // sendReport returns false while the USB host has not mounted the device.
  for (int attempt = 0; attempt < 20; attempt++) {
    if (usb_hid.sendReport(0, report, 8)) {
      return;
    }
    delay(1);
  }
}

static void handle_frame() {
  if (frame_sum(frame, (size_t)need - 1) != frame[need - 1]) {
    return;
  }

  const uint8_t command = frame[3];
  if (command == 0x02 && frame[4] == 8) {
    send_report(&frame[5]);
  }

  uint8_t reply[6] = { 0x57, 0xAB, 0x00, (uint8_t)(command | 0x80), 0x00, 0x00 };
  reply[5] = frame_sum(reply, 5);
  Serial1.write(reply, sizeof(reply));
}

static void reset_parser() {
  got = 0;
  need = 5;
}

void setup() {
  Serial1.setRX(1);
  Serial1.setTX(0);
  Serial1.begin(115200);

  usb_hid.setReportDescriptor(desc_hid_report, sizeof(desc_hid_report));
  usb_hid.setStringDescriptor("OpenCluely HID");
  usb_hid.begin();

  reset_parser();
}

void loop() {
  while (Serial1.available() > 0) {
    const uint8_t byte = (uint8_t)Serial1.read();

    if (got == 0 && byte != 0x57) {
      continue;
    }
    if (got == 1 && byte != 0xAB) {
      got = (byte == 0x57) ? 1 : 0;
      continue;
    }

    frame[got++] = byte;

    if (got == 5) {
      // Data length plus the trailing checksum.
      const uint8_t total = (uint8_t)(5 + frame[4] + 1);
      if (total > sizeof(frame)) {
        reset_parser();
        continue;
      }
      need = total;
    }

    if (got == need) {
      handle_frame();
      reset_parser();
    }
  }
}
