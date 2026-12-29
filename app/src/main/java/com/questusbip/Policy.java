package com.questusbip;

final class Policy {
    static final String[] MODES = {"非圧縮", "LZ4（低遅延）", "Zstandard（高速設定）"};

    static boolean tracker(int vendor, int product) {
        return vendor == 0x0bb4 && product == 0x0321;
    }

    static boolean valid(String ip) {
        if (ip == null || ip.length() > 15) return false;
        String[] parts = ip.split("\\.", -1);
        if (parts.length != 4) return false;
        for (String part : parts) {
            if (!part.matches("0|[1-9][0-9]{0,2}") || Integer.parseInt(part) > 255) return false;
        }
        int first = Integer.parseInt(parts[0]);
        return first > 0 && first != 127 && first < 224;
    }
}
