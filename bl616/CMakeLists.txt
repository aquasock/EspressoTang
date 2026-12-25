# SPDX-License-Identifier: GPL-3.0-or-later
cmake_minimum_required(VERSION 3.15)
find_package(bouffalo_sdk REQUIRED HINTS $ENV{BL_SDK_BASE})
sdk_add_include_directories(. src bluetooth)
set(WIFI $ENV{BL_SDK_BASE}/components/wireless/wl80211)
sdk_add_include_directories(${WIFI} ${WIFI}/include ${WIFI}/macsw)
sdk_add_compile_definitions(-DCONFIG_WL80211_WRAM_MEM_SIZE_LIMIT=0x6000)
sdk_add_static_library(${WIFI}/lib/libwl80211_bl616.a)
sdk_add_compile_options($<$<COMPILE_LANGUAGE:C>:-std=gnu11>)
file(GLOB SOURCES src/*.c bluetooth/*.c wifi/*.c)
list(APPEND SOURCES ${WIFI}/supplicant.c ${WIFI}/country.c)
list(REMOVE_ITEM SOURCES ${CMAKE_CURRENT_SOURCE_DIR}/src/main.c)
target_sources(app PRIVATE ${SOURCES})
set_source_files_properties(src/main.c src/crash.c PROPERTIES
    COMPILE_DEFINITIONS "FIRMWARE_VERSION=\"$ENV{FIRMWARE_VERSION}\"")
# src/crash.c, and bluetooth/tang_ble.c for the next three, and
# bluetooth/tang_btpad.c and src/wifi.c.
foreach(name exception_entry platform_reset bt_id_add bt_id_del bt_le_auto_conn bt_recv
        wl80211_supplicant_set_sta_key_internal)
    sdk_add_link_options(-Wl,--wrap=${name})
endforeach()
sdk_set_main_file(src/main.c)
project(espressotang)
