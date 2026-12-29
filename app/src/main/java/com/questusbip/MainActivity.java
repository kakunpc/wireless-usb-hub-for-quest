package com.questusbip;

import android.app.Activity;
import android.content.Intent;
import android.os.Bundle;
import android.widget.*;

public class MainActivity extends Activity {
    private final String[] permissions = {"android.permission.CAMERA", "horizonos.permission.USB_CAMERA"};
    private EditText address;
    private TextView status;
    private Button start;
    private Spinner mode;
    private Button computers;
    private Lan lan;
    private int selected;
    private String pending;

    private final Runnable refresh = new Runnable() {
        public void run() {
            boolean busy = UsbIpService.running || pending != null;
            computers.setEnabled(!busy);
            mode.setEnabled(!busy);
            address.setEnabled(!busy);
            start.setEnabled(!busy);
            status.setText(UsbIpService.status);
            status.postDelayed(this, 500);
        }
    };

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        ScrollView scroll = new ScrollView(this);
        LinearLayout panel = new LinearLayout(this);
        panel.setOrientation(LinearLayout.VERTICAL);
        panel.setPadding(40, 28, 40, 28);
        scroll.addView(panel);
        setContentView(scroll);
        TextView title = new TextView(this);
        title.setTextSize(21);
        title.setText("VIVE Facial Tracker  ·  0bb4:0321\n許可するPCのIPv4（信頼できるLAN専用・暗号化なし）");
        panel.addView(title);
        address = new EditText(this);
        address.setSingleLine();
        address.setHint("192.168.1.10");
        address.setText(getPreferences(0).getString("pc", ""));
        panel.addView(address);
        computers = new Button(this);
        computers.setText("LAN上のPCを選択");
        panel.addView(computers);
        lan = Lan.get(this);
        computers.setOnClickListener(v -> {
            String[] choices = lan.computers();
            if (choices.length == 0) {
                Toast.makeText(this, "PCが見つかりません。IPv4を直接入力できます", Toast.LENGTH_LONG).show();
                return;
            }
            new android.app.AlertDialog.Builder(this).setTitle("PCのIPv4と照合してください")
                    .setItems(choices, (dialog, i) -> {
                        if (!UsbIpService.running && lan.contains(choices[i])) address.setText(choices[i]);
                    }).show();
        });
        mode = new Spinner(this);
        mode.setAdapter(new ArrayAdapter<>(this, android.R.layout.simple_spinner_dropdown_item, Policy.MODES));
        mode.setSelection(getPreferences(0).getInt("method", 0));
        panel.addView(mode);
        start = new Button(this);
        start.setText("設定を保存して共有開始");
        panel.addView(start);
        start.setOnClickListener(v -> {
            if (UsbIpService.running || pending != null) return;
            String pc = address.getText().toString();
            if (!Policy.valid(pc)) {
                address.setError("PCのIPv4を入力してください");
                return;
            }
            selected = mode.getSelectedItemPosition();
            new android.app.AlertDialog.Builder(this).setTitle("このPCにUSB操作を許可しますか？")
                    .setMessage(pc + "  ·  " + Policy.MODES[selected] +
                            "\n発見情報は未認証です。信頼できるLANでPCのIPv4を確認してください。")
                    .setNegativeButton("キャンセル", null)
                    .setPositiveButton("確認して共有", (dialog, which) -> {
                        if (UsbIpService.running || pending != null) return;
                        getPreferences(0).edit().putString("pc", pc).putInt("method", selected).apply();
                        pending = pc;
                        if (authorized()) launch();
                        else requestPermissions(permissions, 1);
                    }).show();
        });
        Button stop = new Button(this);
        stop.setText("共有停止");
        panel.addView(stop);
        stop.setOnClickListener(v -> {
            pending = null;
            stopService(new Intent(this, UsbIpService.class));
        });
        status = new TextView(this);
        status.setTextSize(18);
        panel.addView(status);
    }

    private boolean authorized() {
        for (String p : permissions) if (checkSelfPermission(p) != 0) return false;
        return true;
    }

    private void launch() {
        if (pending != null && authorized()) {
            startForegroundService(new Intent(this, UsbIpService.class).putExtra("pc", pending).putExtra("method", selected));
        } else if (pending != null) {
            UsbIpService.status = "停止中 · カメラ権限が必要です";
        }
        pending = null;
    }

    @Override public void onRequestPermissionsResult(int code, String[] names, int[] results) {
        if (code == 1) launch();
    }

    @Override protected void onStart() {
        super.onStart();
        lan.listen(pcs -> computers.setText("LAN上のPCを選択  (" + pcs + ")"));
        lan.start();
    }
    @Override protected void onStop() { lan.listen(n -> {}); lan.stop(); super.onStop(); }
    @Override protected void onResume() { super.onResume(); refresh.run(); }
    @Override protected void onPause() { status.removeCallbacks(refresh); super.onPause(); }
}
