// SPDX-License-Identifier: GPL-3.0-or-later
// A USB serial port (CDC ACM), after TinyTang's ports/bl616/usb_cdc_bl616.c.
#include "usb.h"

#include <string.h>

#include "bflb_irq.h"
#include "bl616_glb.h"
#include "usbd_core.h"
#include "usbd_cdc_acm.h"

#define BUS 0
#define IN_EP 0x81
#define OUT_EP 0x02
#define INT_EP 0x83
#define MPS 512
#define CONFIG_SIZE (9 + CDC_ACM_DESCRIPTOR_LEN)

static const uint8_t s_device[] = {
    USB_DEVICE_DESCRIPTOR_INIT(USB_2_0, 0xEF, 0x02, 0x01, 0xFFFF, 0x4554, 0x0100, 0x01),
};
static const uint8_t s_config[] = {
    USB_CONFIG_DESCRIPTOR_INIT(CONFIG_SIZE, 0x02, 0x01, USB_CONFIG_BUS_POWERED, 100),
    CDC_ACM_DESCRIPTOR_INIT(0x00, INT_EP, OUT_EP, IN_EP, MPS, 0x02),
};
static const uint8_t s_qualifier[] = {
    0x0a, USB_DESCRIPTOR_TYPE_DEVICE_QUALIFIER, 0x00, 0x02, 0xEF, 0x02, 0x01, 0x40, 0x01, 0x00,
};

static const uint8_t *device_cb(uint8_t speed)
{
    (void)speed;
    return s_device;
}

static const uint8_t *config_cb(uint8_t speed)
{
    (void)speed;
    return s_config;
}

static const uint8_t *qualifier_cb(uint8_t speed)
{
    (void)speed;
    return s_qualifier;
}

static const char *string_cb(uint8_t speed, uint8_t index)
{
    static const char langid[] = { 0x09, 0x04 };
    (void)speed;
    switch (index) {
    case USB_STRING_LANGID_INDEX: return langid;
    case USB_STRING_MFC_INDEX: return "EspressoTang";
    case USB_STRING_PRODUCT_INDEX: return "BL616";
    case USB_STRING_SERIAL_INDEX: return "1";
    default: return NULL;
    }
}

static const struct usb_descriptor s_descriptor = {
    .device_descriptor_callback = device_cb,
    .config_descriptor_callback = config_cb,
    .device_quality_descriptor_callback = qualifier_cb,
    .string_descriptor_callback = string_cb,
};

// Rings between the tasks and the interrupt. Their sizes are powers of two and
// their positions only ever count up.
#define OUT_RING 8192
#define IN_RING 16384
static uint8_t s_out_ring[OUT_RING], s_in_ring[IN_RING];
static volatile uint32_t s_out_put, s_out_got, s_in_put, s_in_got;

USB_NOCACHE_RAM_SECTION USB_MEM_ALIGNX static uint8_t s_out_packet[MPS];
USB_NOCACHE_RAM_SECTION USB_MEM_ALIGNX static uint8_t s_in_packet[MPS];

static volatile bool s_configured, s_dtr;
static volatile bool s_sending;     // a packet is with the hardware
static volatile bool s_receiving;   // the PC may send one
static volatile uint32_t s_baud;

// These three run in the interrupt, or with interrupts off.
static void send_next(void)
{
    uint32_t n = s_in_put - s_in_got;
    if (s_sending || !s_configured || n == 0)
        return;
    if (n > MPS)
        n = MPS;
    for (uint32_t i = 0; i < n; i++)
        s_in_packet[i] = s_in_ring[(s_in_got + i) % IN_RING];
    s_in_got += n;
    s_sending = true;
    usbd_ep_start_write(BUS, IN_EP, s_in_packet, n);
}

// The PC is held off, and loses nothing, until a whole packet has room.
static void receive_next(void)
{
    if (s_receiving || !s_configured || OUT_RING - (s_out_put - s_out_got) < MPS)
        return;
    s_receiving = true;
    usbd_ep_start_read(BUS, OUT_EP, s_out_packet, MPS);
}

static void event(uint8_t busid, uint8_t what)
{
    (void)busid;
    if (what == USBD_EVENT_CONFIGURED) {
        s_configured = true;
        s_sending = s_receiving = false;
        receive_next();
    } else if (what == USBD_EVENT_RESET || what == USBD_EVENT_DISCONNECTED) {
        s_configured = s_dtr = false;
    }
}

static void received(uint8_t busid, uint8_t ep, uint32_t len)
{
    (void)busid;
    (void)ep;
    for (uint32_t i = 0; i < len; i++)
        s_out_ring[(s_out_put + i) % OUT_RING] = s_out_packet[i];
    s_out_put += len;
    s_receiving = false;
    receive_next();
}

static void sent(uint8_t busid, uint8_t ep, uint32_t len)
{
    (void)busid;
    (void)ep;
    s_sending = false;
    if (s_in_put != s_in_got) {
        send_next();
    } else if (len && len % MPS == 0) {
        // The PC waits for a short packet to end what it is reading.
        s_sending = true;
        usbd_ep_start_write(BUS, IN_EP, NULL, 0);
    }
}

static struct usbd_endpoint s_out_ep = { .ep_addr = OUT_EP, .ep_cb = received };
static struct usbd_endpoint s_in_ep = { .ep_addr = IN_EP, .ep_cb = sent };
static struct usbd_interface s_control, s_data;

void usbd_cdc_acm_set_dtr(uint8_t busid, uint8_t intf, bool dtr)
{
    (void)busid;
    (void)intf;
    s_dtr = dtr;
}

void usbd_cdc_acm_set_line_coding(uint8_t busid, uint8_t intf, struct cdc_line_coding *coding)
{
    (void)busid;
    (void)intf;
    s_baud = coding->dwDTERate;
}

void usb_start(void)
{
    usbd_desc_register(BUS, &s_descriptor);
    usbd_add_interface(BUS, usbd_cdc_acm_init_intf(BUS, &s_control));
    usbd_add_interface(BUS, usbd_cdc_acm_init_intf(BUS, &s_data));
    usbd_add_endpoint(BUS, &s_out_ep);
    usbd_add_endpoint(BUS, &s_in_ep);
    usbd_initialize(BUS, 0, event);
}

void usb_restart(void)
{
    GLB_Set_USB_CLK_From_WIFIPLL(1);
    s_configured = s_dtr = false;
    usbd_deinitialize(BUS);
    usb_start();
}

bool usb_service(void)
{
    return s_baud == SERVICE_BAUD;
}

bool usb_open(void)
{
    return s_configured && s_dtr;
}

void usb_write(const void *data, size_t len)
{
    const uint8_t *p = data;
    const uintptr_t flags = bflb_irq_save();
    if (usb_open()) {
        while (len-- && s_in_put - s_in_got < IN_RING)
            s_in_ring[s_in_put++ % IN_RING] = *p++;
        send_next();
    } else {
        s_in_got = s_in_put;
    }
    bflb_irq_restore(flags);
}

size_t usb_read(uint8_t *out, size_t max)
{
    size_t n = 0;
    while (n < max && s_out_got != s_out_put)
        out[n++] = s_out_ring[s_out_got++ % OUT_RING];
    const uintptr_t flags = bflb_irq_save();
    receive_next();
    bflb_irq_restore(flags);
    return n;
}
