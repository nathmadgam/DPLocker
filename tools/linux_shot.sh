#!/bin/sh
# Saves the window in front, frame included, for the screenshot runs. The first argument is
# a toolkit handle that means nothing to X: linux_shot.sh <handle> <file>
import -window "$(xdotool getactivewindow)" -frame "$2"
