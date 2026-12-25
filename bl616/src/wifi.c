// SPDX-License-Identifier: GPL-3.0-or-later
#include "wifi.h"

#include <stdlib.h>
#include <string.h>

#include "FreeRTOS.h"
#include "queue.h"
#include "task.h"
#include "bflb_mtimer.h"
#include "bflb_sec_trng.h"
#include "macsw.h"
#include "macsw_plat.h"
#include "mm.h"
#include "rfparam_adapter.h"
#include "supplicant.h"
#include "wl80211.h"

#include "bridge.h"
#include "command.h"
#include "frame.h"
#include "parts.h"
#include "store.h"
#include "usb.h"

#define NAME_MAX 32
#define PASSWORD_MAX 64
#define JOIN_MS 20000       // one attempt, its scan included
#define RETRY_MS 1000       // then twice as long each time
#define RETRY_MOST_MS 30000
#define TELL_MS 2000
#define GOOD_MS 10000       // a start that has not crashed by now was good
#define GIVE_UP_MS 60000    // not joined by now: Bluetooth gets the radio at the next power-up
#define KEPT 3              // a command's result: done, and it counts from the next power-up on
#define HELD_MOST 24576     // of frames on their way to EspressoOS

typedef struct {
    uint8_t failed;         // why it was given up last time, or 0
    uint8_t name_len, password_len;
    uint8_t name[NAME_MAX], password[PASSWORD_MAX];
} network_t;

typedef struct {
    uint16_t len;
    uint8_t frame[];
} held_t;

static network_t s_kept;    // name_len 0 for none
static volatile enum { IDLE, JOINING, JOINED } s_state;
static volatile bool s_keyed;   // the network has proved that it knows the password
static bool s_needs_key;
static volatile bool s_by_hand; // a command is at it, not the manager
static volatile int s_reason;   // of the last that failed or ended
static uint64_t s_since;        // when s_state was set, for JOINING
static bool s_up;
static uint64_t s_up_since;
static volatile bool s_gave_up; // and Bluetooth has the next power-up for that reason only
static volatile bool s_scanned;
static TaskHandle_t s_manager;
static QueueHandle_t s_queue;
static volatile size_t s_held;
static struct { uint32_t in, out, in_lost, out_lost; } s_count;

static uint64_t now(void)
{
    return bflb_mtimer_get_time_ms();
}

void wifi_event(int code, int value)
{
    switch (code) {
    case WL80211_EVT_SCAN_DONE:
        s_scanned = true;
        return;
    case WL80211_EVT_STA_CONNECTED:
        s_state = JOINED;
        break;
    case WL80211_EVT_STA_DISCONNECTED:
        s_reason = value >> 16;
        s_state = IDLE;
        break;
    default:
        return;
    }
    if (s_manager)
        xTaskNotifyGive(s_manager);
}

// The WPA code calls this with each key it has agreed on. Anyone can give an
// open network a known one's name: without a key, one that was joined with a
// password is not used.
int __real_wl80211_supplicant_set_sta_key_internal(uint8_t vif, uint8_t sta, wpa_alg_t alg, int index, int set_tx,
    uint8_t *seq, size_t seq_len, uint8_t *key, size_t key_len, bool pairwise);
int __wrap_wl80211_supplicant_set_sta_key_internal(uint8_t vif, uint8_t sta, wpa_alg_t alg, int index, int set_tx,
    uint8_t *seq, size_t seq_len, uint8_t *key, size_t key_len, bool pairwise)
{
    const int code = __real_wl80211_supplicant_set_sta_key_internal(vif, sta, alg, index, set_tx, seq, seq_len,
                                                                    key, key_len, pairwise);
    if (code == 0 && pairwise && key_len && alg != WIFI_WPA_ALG_NONE)
        s_keyed = true;
    return code;
}

static bool joined(void)
{
    return s_state == JOINED && (s_keyed || !s_needs_key);
}

// ---- frames ----

void wifi_received(const uint8_t *frame, size_t len)
{
    held_t *held = NULL;
    if (joined() && bridge.linked && len && len <= ETHERNET_MAX && s_held + len <= HELD_MOST)
        held = kmalloc(sizeof(*held) + len, MM_FLAG_HEAP_OCRAM_0);
    if (held) {
        held->len = len;
        memcpy(held->frame, frame, len);
        taskENTER_CRITICAL();
        s_held += len;
        taskEXIT_CRITICAL();
        if (xQueueSend(s_queue, &held, 0) == pdTRUE) {
            s_count.in++;
            return;
        }
        taskENTER_CRITICAL();
        s_held -= len;
        taskEXIT_CRITICAL();
        kfree(held);
    }
    s_count.in_lost++;
}

static void frames(void *arg)
{
    (void)arg;
    uint8_t count = 0;
    for (;;) {
        held_t *held;
        if (xQueueReceive(s_queue, &held, portMAX_DELAY) != pdTRUE)
            continue;
        uint8_t part[LINK_DATA_MAX];
        size_t at = 0, n;
        while ((n = parts_next(held->frame, held->len, &at, &count, part)))
            link_send(MSG_FRAME, part, n);
        taskENTER_CRITICAL();
        s_held -= held->len;
        taskEXIT_CRITICAL();
        kfree(held);
    }
}

void wifi_part(const uint8_t *data, size_t len)
{
    static parts_t parts; // the reading task's only
    const size_t whole = parts_take(&parts, data, len);
    if (!whole)
        return;
    if (joined() && whole >= 14 && wifi_output(parts.frame, whole))
        s_count.out++;
    else
        s_count.out_lost++;
}

// ---- the network ----

// Those of the SDK's country.c.
static const char s_countries[] =
    "AT AU BE BG BR CA CH CN CO CY CZ DE DK DO EE ES EU FI FR GB GR GT "
    "HR HU IE IL IN IT JP KR LT LU LV MT MX NL NZ PA PL PR PT RO SE SI "
    "SK TH TW US UZ WW ";

static bool known(const char *code)
{
    const char *at = strlen(code) == 2 ? strstr(s_countries, code) : NULL;
    return at && (at - s_countries) % 3 == 0;
}

static const char *country(void)
{
    static char code[3];
    if (store_read(STORE_COUNTRY, code, 2) != 2 || !known(code))
        strcpy(code, "US");
    return code;
}

static int choose(const char *code)
{
    if (!known(code)) {
        command_printf("wifi: one of: %s\n", s_countries);
        return 1;
    }
    if (!store_write(STORE_COUNTRY, code, 2)) {
        command_printf("wifi: NOT SAVED\n");
        return 1;
    }
    if (s_up && wl80211_set_country_code(country())) {
        command_printf("wifi: saved, but not taken until the next power-up\n");
        return 1;
    }
    return 0;
}

static bool keep(const network_t *network)
{
    s_kept = *network;
    // Twice, so that neither of the store's two copies has an old password.
    return store_write(STORE_NETWORK, network, sizeof(*network)) &&
           store_write(STORE_NETWORK, network, sizeof(*network));
}

static void begin(const network_t *network)
{
    struct wl80211_connect_params params = { .mfp = WL80211_MFP_OPTIONAL };
    memcpy(params.ssid, network->name, network->name_len);
    memcpy(params.password, network->password, network->password_len);
    s_reason = 0;
    s_keyed = false;
    s_needs_key = network->password_len != 0;
    s_since = now();
    s_state = JOINING;
    if (wl80211_sta_connect(&params)) {
        s_reason = WLAN_FW_CONNECT_PARAMS_ERROR;
        s_state = IDLE;
    }
    memset(&params, 0, sizeof(params));
}

static void leave(void)
{
    if (s_state == IDLE)
        return;
    wl80211_sta_disconnect();
    for (int i = 0; i < 150 && s_state != IDLE; i++)
        vTaskDelay(pdMS_TO_TICKS(20));
    s_state = IDLE;
}

static int signal(void)
{
    int dbm = 0;
    return joined() && wl80211_cntrl(WL80211_CTRL_STA_GET_RSSI, &dbm) == 0 ? dbm : 0;
}

// What EspressoOS must know. Told again and again, it need not ask.
static void tell(void)
{
    uint8_t out[16] = { joined() };
    wl80211_cntrl(WL80211_CTRL_STA_GET_MAC, out + 1);
    out[7] = (uint8_t)signal();
    bflb_trng_readlen(out + 8, 8);
    link_send(MSG_NETWORK, out, sizeof(out));
}

// Without a network there is no way in but USB, so a keyboard must be able to
// connect after the next power-up. If the network turns up after all, it stays.
static void give_up(bool is, bool ever)
{
    if (is && (s_gave_up || s_kept.failed)) {
        network_t network = s_kept;
        network.failed = 0;
        keep(&network);
        if (s_gave_up)
            radio_choose(RADIO_WIFI);
        s_gave_up = false;
    } else if (!ever && !s_gave_up && now() - s_up_since > GIVE_UP_MS && radio_choice() == RADIO_WIFI) {
        s_gave_up = true;
        network_t network = s_kept;
        network.failed = s_reason > 0 && s_reason < 256 ? s_reason : WLAN_FW_AUTH_OR_ASSOC_RESPONSE_TIMEOUT_FAILURE;
        keep(&network);
        radio_choose(RADIO_BLUETOOTH);
    }
}

static void manager(void *arg)
{
    uint64_t told = 0, next = 0;
    uint32_t wait = RETRY_MS, starts = 0;
    bool was = false, ever = false, marked = false;
    (void)arg;
    for (;;) {
        ulTaskNotifyTake(pdTRUE, pdMS_TO_TICKS(200));
        const bool is = joined();
        ever |= is;
        if (is && !was) {
            wl80211_sta_set_ps(0);
            wait = RETRY_MS;
            next = 0;
        } else if (!is && was) {
            next = now() + RETRY_MS;
        }
        if (is != was || starts != bridge.starts || now() - told > TELL_MS) {
            was = is;
            starts = bridge.starts;
            told = now();
            tell();
        }
        if (!marked && now() - s_up_since > GOOD_MS) {
            start_worked(START_WIFI);
            marked = true;
        }
        if (s_by_hand)
            continue;
        give_up(is, ever);
        if (is)
            continue;
        if (s_state != IDLE) {
            if (now() - s_since < JOIN_MS)
                continue;
            leave();
        }
        if (!s_kept.name_len || now() < next)
            continue;
        if (next) {
            wait = wait * 2 < RETRY_MOST_MS ? wait * 2 : RETRY_MOST_MS;
        }
        begin(&s_kept);
        next = now() + wait;
    }
}

static bool start(void)
{
    extern const char *wl80211_default_country;
    if (s_up)
        return true;
    if (!radio_take(RADIO_WIFI))
        return false;
    start_trying(START_WIFI);
    wl80211_default_country = country();
    if (rfparam_init(0, NULL, 0) != 0)
        return false;
    s_queue = xQueueCreate(64, sizeof(held_t *));
    if (!s_queue)
        return false;
    wifi_task_create();
    wl80211_init();
    usb_restart();
    s_up_since = now();
    xTaskCreate(frames, "frames", 768, NULL, 12, NULL);
    xTaskCreate(manager, "wifi", 1024, NULL, 11, &s_manager);
    return s_up = true;
}

bool wifi_load(void)
{
    if (store_read(STORE_NETWORK, &s_kept, sizeof(s_kept)) != sizeof(s_kept) ||
        s_kept.name_len > NAME_MAX || s_kept.password_len > PASSWORD_MAX)
        memset(&s_kept, 0, sizeof(s_kept));
    return wifi_has_network();
}

bool wifi_has_network(void)
{
    return s_kept.name_len != 0;
}

void wifi_boot(void)
{
    start();
}

const char *wifi_text(void)
{
    return !s_up ? "failed" : joined() ? "joined" : "not joined";
}

// ---- commands ----

// Anyone can name a network, and a terminal obeys some bytes.
static const char *plain(const char *name)
{
    static char text[NAME_MAX + 1];
    size_t n = 0;
    for (; name && name[n] && n < NAME_MAX; n++)
        text[n] = (uint8_t)name[n] < 0x20 || name[n] == 0x7f ? '?' : name[n];
    text[n] = '\0';
    return n ? text : "(hidden)";
}

static int louder(const void *a, const void *b)
{
    return (*(struct wl80211_scan_result_item *const *)b)->rssi - (*(struct wl80211_scan_result_item *const *)a)->rssi;
}

static int scan(void)
{
    if (s_state == JOINING) { // it is scanning itself
        s_by_hand = true;
        leave();
    }
    s_scanned = false;
    if (wl80211_scan(NULL)) {
        command_printf("wifi: cannot scan\n");
        return 1;
    }
    for (int i = 0; i < 500 && !s_scanned; i++)
        vTaskDelay(pdMS_TO_TICKS(20));
    if (!s_scanned) {
        command_printf("wifi: the scan did not end\n");
        return 1;
    }
    struct wl80211_scan_result_item *item, *found[40];
    size_t n = 0;
    RB_FOREACH(item, _scan_result_tree, &wl80211_scan_result) {
        if (n < sizeof(found) / sizeof(found[0]))
            found[n++] = item;
    }
    qsort(found, n, sizeof(found[0]), louder);
    for (size_t i = 0; i < n; i++)
        command_printf("%4d dBm  channel %2u  %-5s %s\n", found[i]->rssi, found[i]->channel,
            found[i]->flags & WL80211_SCAN_AP_RESULT_FLAGS_HAS_RSN ? "WPA2+" :
            found[i]->flags & WL80211_SCAN_AP_RESULT_FLAGS_HAS_WPA ? "WPA" : "open",
            plain(found[i]->ssid));
    if (n == 0)
        command_printf("wifi: no networks in range\n");
    return 0;
}

static const char *reason(int code)
{
    switch (code) {
    case WLAN_FW_SCAN_NO_BSSID_AND_CHANNEL:
        return "no network of that name in range (2.4 GHz only)";
    case WLAN_FW_4WAY_HANDSHAKE_ERROR_PSK_TIMEOUT_FAILURE:
    case WLAN_FW_4WAY_HANDSHAKE_TX_DEAUTH_FRAME_TRANSMIT_FAILURE:
    case WLAN_FW_4WAY_HANDSHAKE_TX_DEAUTH_FRAME_ALLOCATE_FAIILURE:
    case WLAN_FW_DEAUTH_IN_4WAY:
    case WLAN_FW_4WAY_HANDSHAKE_EAPOL3_TIMEOUT:
    case WLAN_FW_SAE_CONFIRM_FAIL:
        return "wrong password";
    case WLAN_FW_AUTHENTICATION_FAIILURE:
        return "refused; most likely the password is wrong";
    case WLAN_FW_NETWORK_SECURITY_NOMATCH:
    case WLAN_FW_AP_STA_ENCRYPTION_TYPE_MISMATCH:
        return "the network needs a password, or takes none";
    case WLAN_FW_BEACON_LOSS:
    case WLAN_FW_TRAFFIC_LOSS:
        return "out of range";
    default:
        return NULL;
    }
}

static void say_reason(int code)
{
    const char *text = reason(code);
    if (text)
        command_printf("%s\n", text);
    else
        command_printf("no answer from the network (reason %d)\n", code);
}

// EspressoOS's `wifi` sends names and passwords in hex: they may hold anything.
static bool from_hex(const char *text, uint8_t *out, uint8_t *len, size_t max)
{
    const size_t n = strlen(text);
    if (n % 2 || n / 2 > max)
        return false;
    for (size_t i = 0; i < n; i += 2) {
        char *end, pair[3] = { text[i], text[i + 1] };
        out[i / 2] = strtoul(pair, &end, 16);
        if (*end || !out[i / 2])
            return false;
    }
    *len = n / 2;
    return true;
}

static bool try(const network_t *network)
{
    // A network at times does not answer at once.
    for (int i = 0; i < 3; i++) {
        begin(network);
        while (s_state != IDLE && !joined() && now() - s_since < JOIN_MS && !command_stopped())
            vTaskDelay(pdMS_TO_TICKS(50));
        if (joined())
            return true;
        if (s_state == JOINED)
            s_reason = WLAN_FW_NETWORK_SECURITY_NOMATCH;
        const int why = s_reason;
        leave();
        s_reason = why;
        if (command_stopped())
            return false;
        if (i && reason(s_reason))
            return false;
        vTaskDelay(pdMS_TO_TICKS(500));
    }
    return false;
}

static int join(int argc, char **argv)
{
    network_t network = { 0 };
    if (!from_hex(argv[2], network.name, &network.name_len, NAME_MAX) || !network.name_len ||
        (argc == 4 && !from_hex(argv[3], network.password, &network.password_len, PASSWORD_MAX))) {
        command_printf("wifi: a name has 1 to 32 bytes, a password 8 to 64\n");
        return 1;
    }
    if (radio_now() == RADIO_BLUETOOTH) {
        const bool kept = keep(&network);
        memset(&network, 0, sizeof(network));
        command_printf(kept ? "wifi: kept, and not tried: Bluetooth has the radio. `wifi on`, and then a power\n"
                              "cycle, gives it to Wi-Fi\n" : "wifi: NOT SAVED\n");
        return kept ? KEPT : 1;
    }
    if (!start()) {
        memset(&network, 0, sizeof(network));
        command_printf("wifi: did not start\n");
        return 1;
    }
    leave();
    const bool good = try(&network);
    if (!good) {
        command_printf("wifi: not joined: ");
        say_reason(s_reason);
    } else if (s_gave_up = false, !keep(&network) || !radio_choose(RADIO_WIFI)) {
        command_printf("wifi: joined, but NOT SAVED for the next power-up\n");
    } else {
        command_printf("wifi: joined\n");
    }
    memset(&network, 0, sizeof(network));
    return !good;
}

static int status(void)
{
    command_printf("wifi: ");
    if (joined())
        command_printf("joined %.*s, %d dBm, channel %d\n", s_kept.name_len, s_kept.name, signal(),
                       wl80211_sta_get_channel());
    else if (!s_kept.name_len)
        command_printf("no network is kept; `wifi join NAME`\n");
    else if (!s_up) {
        command_printf("off%s; %.*s is kept\n", radio_now() == RADIO_BLUETOOTH ? ", Bluetooth has the radio" : "",
                       s_kept.name_len, s_kept.name);
        if (!start_allowed(START_WIFI))
            command_printf("its last two starts failed; `wifi on` allows it again\n");
        else if (s_kept.failed) {
            command_printf("not joined last time: ");
            say_reason(s_kept.failed);
        }
    }
    else {
        command_printf("looking for %.*s", s_kept.name_len, s_kept.name);
        if (s_reason) {
            command_printf("; last time: ");
            say_reason(s_reason);
        } else {
            command_printf("\n");
        }
    }
    command_printf("from the next power-up on: %s\n", radio_name(radio_next(wifi_has_network())));
    command_printf("country: %s\n", country());
    if (s_up)
        command_printf("frames: %u in, %u out, lost %u in, %u out\nbl616 free: %u and %u bytes\n",
                       (unsigned)s_count.in, (unsigned)s_count.out, (unsigned)s_count.in_lost,
                       (unsigned)s_count.out_lost, (unsigned)kfree_size(MM_HEAP_OCRAM_0),
                       (unsigned)kfree_size(MM_HEAP_WRAM_0));
    return !joined();
}

static int turn(bool on)
{
    if (on && !s_kept.name_len)
        return status();
    s_gave_up = false;
    if (on && !start_allowed(START_WIFI))
        start_forgive(START_WIFI);
    if ((on || radio_choice() == RADIO_WIFI) && !radio_choose(on ? RADIO_WIFI : RADIO_BLUETOOTH)) {
        command_printf("wifi: NOT SAVED\n");
        return 1;
    }
    if (!on) {
        command_printf(radio_now() == RADIO_WIFI ? "wifi: off after a power cycle, and Bluetooth on\n" :
                                                   "wifi: off, and stays off\n");
        return 0;
    }
    if (radio_now() == RADIO_BLUETOOTH) {
        command_printf("wifi: on after a power cycle, and Bluetooth off. If the network cannot be joined in\n"
                       "a minute, the power cycle after that brings Bluetooth back\n");
        return KEPT;
    }
    if (joined())
        return status();
    if (!start()) {
        command_printf("wifi: did not start\n");
        return 1;
    }
    leave();
    if (try(&s_kept))
        return status();
    command_printf("wifi: not joined: ");
    say_reason(s_reason);
    return 1;
}

static int forget(void)
{
    const network_t none = { 0 };
    leave();
    s_gave_up = false;
    const bool good = keep(&none) && (radio_choice() != RADIO_WIFI || radio_choose(RADIO_BLUETOOTH));
    command_printf(good ? "wifi: forgotten, and off\n" : "wifi: NOT FORGOTTEN\n");
    return !good;
}

int wifi_command(int argc, char **argv)
{
    const char *what = argc > 1 ? argv[1] : "status";
    if (!strcmp(what, "status") && argc <= 2)
        return status();
    if (!strcmp(what, "country") && argc <= 3) {
        if (argc == 3 && choose(argv[2]))
            return 1;
        command_printf("wifi: country %s\n", country());
        return 0;
    }
    int code = 2;
    s_by_hand = true;
    if (!strcmp(what, "off") && argc == 2)
        code = turn(false);
    else if (!strcmp(what, "on") && argc == 2)
        code = turn(true);
    else if (!strcmp(what, "forget") && argc == 2)
        code = forget();
    else if (!strcmp(what, "join") && (argc == 3 || argc == 4))
        code = join(argc, argv);
    else if (!strcmp(what, "scan") && argc == 2) {
        code = 1;
        if (radio_now() == RADIO_BLUETOOTH)
            command_printf("wifi: cannot scan, Bluetooth has the radio. `wifi join NAME` keeps a network\n");
        else if (!start())
            command_printf("wifi: did not start\n");
        else
            code = scan();
    } else {
        command_printf("wifi: no such command\n");
    }
    s_by_hand = false;
    return code;
}
