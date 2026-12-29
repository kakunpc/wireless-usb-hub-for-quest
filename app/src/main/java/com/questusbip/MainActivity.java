package com.questusbip;

import android.app.*;
import android.content.Intent;
import android.os.*;
import android.view.View;
import android.widget.*;
import java.util.concurrent.*;

public class MainActivity extends Activity {
    private final String[] permissions = {"android.permission.CAMERA", "horizonos.permission.USB_CAMERA"};
    private final Handler main = new Handler(Looper.getMainLooper());
    private LinearLayout panel, settings;
    private TextView status, diagnostics;
    private Button computers, pair, forget;
    private EditText address;
    private CheckBox legacy;
    private Lan lan;
    private Spinner mode;
    private String selected="", pending, message="";
    private boolean raw;
    private int method;
    private Pairing waiting;
    private boolean foreground;
    private Runnable pendingPrompt;
    private void showPrompt() {
        if (foreground && pendingPrompt!=null) {
            Runnable show=pendingPrompt;
            pendingPrompt=null;
            show.run();
        }
    }
    private AlertDialog prompt;

    private final Runnable refresh = new Runnable() {
        public void run() {
            boolean busy = UsbIpService.running || pending != null || waiting != null;
            for (int i=0; i<settings.getChildCount(); i++) settings.getChildAt(i).setEnabled(!busy);
            computers.setText(lan.title(selected)+"  ▾");
            boolean known=Pairing.store(MainActivity.this).contains(selected);
            pair.setEnabled(!busy && !known && !legacy.isChecked());
            forget.setEnabled(!busy && known);
            diagnostics.setText(lan.report());
            status.setText(UsbIpService.running || message.isEmpty() ? UsbIpService.status : message);
            main.postDelayed(this,500);
        }
    };

    private Button button(LinearLayout parent,String name,View.OnClickListener listener) {
        Button b=new Button(this);
        b.setText(name);
        parent.addView(b);
        b.setOnClickListener(listener);
        return b;
    }

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        lan=Lan.get(this);
        selected=getPreferences(0).getString("selected","");
        if (!Pairing.store(this).contains(selected)) selected="";
        ScrollView scroll=new ScrollView(this);
        panel=new LinearLayout(this);
        panel.setOrientation(LinearLayout.VERTICAL);
        panel.setPadding(36,20,36,24);
        scroll.addView(panel);
        setContentView(scroll);
        TextView heading=new TextView(this);
        heading.setText("VIVE Facial Tracker   /   PCとの接続");
        heading.setTextSize(22);
        panel.addView(heading);
        diagnostics=new TextView(this);
        diagnostics.setTextSize(16);
        panel.addView(diagnostics);
        LinearLayout actions=new LinearLayout(this);
        panel.addView(actions);
        button(actions,"再探索",v -> lan.refresh());
        button(actions,"UDP探索 60秒",v -> new AlertDialog.Builder(this)
            .setMessage("信頼できる同一LANだけで使用してください。PC側でもUDP探索を押します。")
            .setPositiveButton("探索", (d,w)->lan.fallback()).setNegativeButton("戻る",null).show());
        status=new TextView(this);
        status.setTextSize(18);
        panel.addView(status);
        settings=new LinearLayout(this);
        settings.setOrientation(LinearLayout.VERTICAL);
        panel.addView(settings);
        computers=button(settings,"PCを選択",v -> {
            String[] ids=lan.computers();
            String[] names=new String[ids.length+1];
            for(int i=0;i<ids.length;i++) names[i]=lan.title(ids[i]);
            names[ids.length]="一覧にないPCからの登録を待つ";
            new AlertDialog.Builder(this).setTitle("登録済みPC / LANで検出した候補")
                .setItems(names,(d,i)->{selected=i<ids.length ? ids[i] : ""; message="";}).show();
        });
        pair=button(settings,"初回ペアリングを待つ",v -> enroll());
        mode=new Spinner(this);
        mode.setAdapter(new ArrayAdapter<>(this,android.R.layout.simple_spinner_dropdown_item,Policy.MODES));
        mode.setSelection(getPreferences(0).getInt("method",0));
        settings.addView(mode);
        button(settings,"共有開始",v -> {
            if (waiting!=null || pending!=null || UsbIpService.running) return;
            method=mode.getSelectedItemPosition();
            raw=legacy.isChecked();
            if (raw) {
                String ip=address.getText().toString();
                if (!Policy.privateIp(ip)) {address.setError("PCのIPv4を確認してください");return;}
                new AlertDialog.Builder(this).setTitle("旧版の平文共有")
                    .setMessage("TLS認証なしで "+ip+" にUSB操作を許可しますか？")
                    .setPositiveButton("平文で共有",(d,w)->begin(ip)).setNegativeButton("戻る",null).show();
            } else if (Pairing.store(this).contains(selected)) begin(selected);
            else message="PCを選択して初回ペアリングを行ってください";
        });
        button(panel,"共有停止 / 登録待機を中止",v -> {
            pending=null;
            cancelPair();
            message="";
            stopService(new Intent(this,UsbIpService.class));
        });
        forget=button(settings,"選択したPCの登録を削除",v -> {
            String id=selected;
            new AlertDialog.Builder(this).setMessage(lan.title(id)+" の登録を削除しますか？再登録時はPC側でも削除してください。")
                .setPositiveButton("削除",(d,w)->{
                    if (Pairing.store(this).edit().remove(id).commit()) {selected="";message="登録を削除しました";}
                }).setNegativeButton("戻る",null).show();
        });
        legacy=new CheckBox(this);
        legacy.setSaveEnabled(false);
        legacy.setText("旧CLI互換の平文モード（未認証・手動IP限定）");
        settings.addView(legacy);
        address=new EditText(this);
        address.setHint("旧CLI用PCのIPv4");
        address.setVisibility(View.GONE);
        settings.addView(address);
        legacy.setOnCheckedChangeListener((b,on)->address.setVisibility(on?View.VISIBLE:View.GONE));
    }

    private void enroll(){
        if(waiting!=null || lan.local()==null){message="Wi-Fiを確認してください";return;}
        final Pairing task=new Pairing(this,lan.local(),selected);
        waiting=task;
        lan.start(); // Hold discovery during the explicit, time-limited registration.
        message="鍵を準備中…";
        main.postDelayed(()->{if(waiting==task){cancelPair();message="待機時間切れ。端末分離・VPN・TCP 3242を確認してください";}},120000);
        new Thread(()->{
            String[] candidate={""};
            try{
                task.listen(4,(code)->{
                    ArrayBlockingQueue<Boolean> answer=new ArrayBlockingQueue<>(1);
                    main.post(()->{
                        if(waiting!=task){answer.offer(false);return;}
                        pendingPrompt=()->prompt=new AlertDialog.Builder(this).setTitle("PCと両方の照合値が一致しますか？")
                                .setMessage(code+"\n一致した場合だけ両端で登録してください。")
                                .setPositiveButton("一致・登録",(d,w)->{
                                    if (waiting==task && answer.offer(true)) {
                                        message="Questで承認済み。PCの承認と保存を待っています";
                                    }
                                })
                                .setNegativeButton("拒否",(d,w)->answer.offer(false))
                                .setOnCancelListener(d->answer.offer(false)).show();
                        showPrompt();
                    });
                    return Boolean.TRUE.equals(answer.poll(70,TimeUnit.SECONDS));
                },()->main.post(()->{if(waiting==task){lan.pairing=true;lan.refresh();message="PCでこのQuestを選択し「初回登録」を押してください（120秒）。照合時はこの画面に戻ってください";}}));
                candidate[0]=task.registered;
            }catch(Exception ex){
                if(task.failure.isEmpty()) task.failure="登録待機に失敗 "+ex.getClass().getSimpleName()+"。Wi-FiとTCP 3242を確認してください";
            }finally{
                task.close();
                main.post(()->{
                    if(waiting!=task)return;
                    cancelPair();
                    if (candidate[0].isEmpty()) {message=task.failure.isEmpty() ? "登録中止。PCの選択と登録状態を確認してください" : task.failure;return;}
                    selected=candidate[0];
                    getPreferences(0).edit().putString("selected",selected).apply();
                    message="登録完了。方式を選び、共有開始を押してください";
                });
            }
        },"TLS-enroll").start();
    }
    private void cancelPair(){
        if(waiting!=null){waiting.close();waiting=null;lan.pairing=false;lan.stop();}
        pendingPrompt=null;
        if(prompt!=null){prompt.cancel();prompt=null;}
    }
    private void begin(String target){
        pending=target;message="";
        if (!raw) getPreferences(0).edit().putString("selected",target).apply();
        getPreferences(0).edit().putInt("method",method).apply();
        if(authorized())launch();else requestPermissions(permissions,1);
    }
    private boolean authorized(){
        for(String p:permissions)if(checkSelfPermission(p)!=0)return false;
        return true;
    }
    private void launch(){
        if(pending!=null && authorized())startForegroundService(new Intent(this,UsbIpService.class)
            .putExtra("pc",pending).putExtra("method",method).putExtra("legacy",raw));
        else if(pending!=null)message="カメラ権限が必要です";
        pending=null;
    }
    @Override public void onRequestPermissionsResult(int code,String[] names,int[] results){if(code==1)launch();}
    @Override protected void onStart(){super.onStart();lan.start();}
    @Override protected void onStop(){
        // Keep the explicit 120-second wait alive while the user operates Windows.
        // No approval is granted in the background.
        if (isFinishing()) cancelPair();
        lan.stop();
        super.onStop();
    }
    @Override protected void onDestroy(){
        cancelPair();
        main.removeCallbacksAndMessages(null);
        super.onDestroy();
    }
    @Override protected void onResume(){super.onResume();foreground=true;showPrompt();refresh.run();}
    @Override protected void onPause(){foreground=false;main.removeCallbacks(refresh);super.onPause();}
}
