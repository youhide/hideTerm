# Opening from other programs

Other programs and scripts can ask hideTerm to run something. It opens in a new
tab of the window in front, or in a new window if there is none.

## From a command line or a script

```bash
hideterm -e htop
```

Everything after `-e` is the program and its arguments, as they are. It starts
in the folder where you ran `hideterm`. The tab closes when the program ends.

To use the shell's own features, such as `&&`, call the shell:

```bash
hideterm -e bash -c 'make && make install'
```

On macOS, `hideterm` is inside the app:

```bash
/Applications/hideTerm.app/Contents/MacOS/hideterm -e htop
```

It needs hideTerm 0.1.18 or later. `hideterm --version` says which one you
have.

- If hideTerm is already open, `hideterm` returns right away and does not wait
  for the program.
- The program gets the environment of the hideTerm that is open, not that of
  your script. Pass what it needs as arguments.

## `.command` files on macOS

To run a `.command` file in hideTerm, use **Open With** in the Finder, or:

```bash
open -a hideTerm script.command
```

The file must be executable (`chmod +x script.command`). Terminal stays the
default app for these files unless you change it in the Finder.

macOS does not let a script you downloaded run until you allow it. If you
trust it, allow it in **System Settings**, under **Privacy & Security**.
