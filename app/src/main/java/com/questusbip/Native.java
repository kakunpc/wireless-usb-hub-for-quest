package com.questusbip;

final class Native {
    static { System.loadLibrary("questusbip"); }

    static native boolean start(int fd, byte[] descriptors, String name, String pc, int method, String local, boolean authenticated);
    static native void exchange(int fd);
    static native void stop();
    static native int state(); // 0 ended, 1 listening, 2 imported
}
