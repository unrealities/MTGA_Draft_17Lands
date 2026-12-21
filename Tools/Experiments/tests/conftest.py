import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
KIT = os.path.dirname(HERE)
ROOT = os.path.abspath(os.path.join(KIT, "..", ".."))

# The kit first: the other tools have modules of their own.
sys.path[:0] = [KIT, os.path.join(KIT, "..", "AdvisorReplay"), os.path.join(KIT, "..", "DeckScoreFit"), ROOT]
