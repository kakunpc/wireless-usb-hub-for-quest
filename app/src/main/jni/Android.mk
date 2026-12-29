LOCAL_PATH := $(call my-dir)
include $(CLEAR_VARS)
LOCAL_MODULE := questusbip
ROOT := ../../../..
ZSTD := $(ROOT)/vendor/zstd-1.6.0/lib
LZ4 := $(ROOT)/vendor/lz4-1.12.0/lib
LOCAL_C_INCLUDES := $(LOCAL_PATH)/$(ROOT)/codec $(LOCAL_PATH)/$(ZSTD) $(LOCAL_PATH)/$(LZ4)
Z_SOURCES := $(foreach dir,common compress decompress,$(wildcard $(LOCAL_PATH)/$(ZSTD)/$(dir)/*.c))
LOCAL_SRC_FILES := usbip.c $(ROOT)/codec/record.c $(LZ4)/lz4.c $(Z_SOURCES:$(LOCAL_PATH)/%=%)
LOCAL_LDLIBS := -llog
LOCAL_CFLAGS := -O2 -Wall -DZSTD_DISABLE_ASM=1 -DZSTD_LEGACY_SUPPORT=0
include $(BUILD_SHARED_LIBRARY)
