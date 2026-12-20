package android.database;

/** Harness shim: queries answer null in renders. */
public interface Cursor {
    boolean moveToFirst();

    boolean moveToNext();

    int getColumnIndex(String name);

    String getString(int index);

    void close();
}
