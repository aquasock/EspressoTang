# SPDX-License-Identifier: GPL-3.0-or-later
cmake_minimum_required(VERSION 3.15)
find_package(bouffalo_sdk REQUIRED HINTS $ENV{BL_SDK_BASE})
sdk_add_include_directories(. src)
sdk_add_compile_options($<$<COMPILE_LANGUAGE:C>:-std=gnu11>)
file(GLOB SOURCES src/*.c)
list(REMOVE_ITEM SOURCES ${CMAKE_CURRENT_SOURCE_DIR}/src/main.c)
target_sources(app PRIVATE ${SOURCES})
set_source_files_properties(src/main.c PROPERTIES
    COMPILE_DEFINITIONS "FIRMWARE_VERSION=\"$ENV{FIRMWARE_VERSION}\"")
sdk_set_main_file(src/main.c)
project(espressotang)
