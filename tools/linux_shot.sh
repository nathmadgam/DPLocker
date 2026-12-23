#!/bin/sh
# Saves a window, frame included, for the screenshot runs: linux_shot.sh <window id> <file>
import -window "$1" -frame "$2"
