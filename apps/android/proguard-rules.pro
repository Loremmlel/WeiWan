# Rust binds Native's exported JNI methods and calls these Kotlin methods by name.
-keep class app.weiwan.player.Native {
    native <methods>;
    java.lang.String hanFonts();
    java.lang.String decoder(java.lang.String, java.lang.String);
    void catalogChanged();
}
-keepclassmembers class app.weiwan.player.PlayerActivity {
    void command(java.lang.String, long);
}
