package com.questusbip;

public class PolicyTest {
    public static void main(String[] args) {
        assert Policy.valid("192.168.0.255");
        for (String ip : new String[]{null, "", "1", "1.2.3.4 ", "1.01.2.3", "0.0.0.0",
                "127.0.0.1", "224.1.1.1", "10.0.0.256", "::1", "example.com"}) assert !Policy.valid(ip);
        assert Policy.tracker(0xbb4, 0x321);
        assert !Policy.tracker(0xbb4, 0x322);
        assert !Policy.tracker(0, 0x321);
    }
}
