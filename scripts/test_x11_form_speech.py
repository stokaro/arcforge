"""Match the spoken button and role even when Orca marks individual words."""

import unittest

from check_x11_form_speech import spoken_button


class SpeechTests(unittest.TestCase):
    def test_spoken_label_across_word_markers(self):
        message = ('<speak><mark name="0:4"/>More <mark name="5:12"/>Options '
                   '<mark name="13:17"/>push <mark name="18:25"/>button.</speak>')
        self.assertTrue(spoken_button(message, "More Options"))
        self.assertFalse(spoken_button(message, "Fewer Options"))

    def test_plain_text_and_role(self):
        self.assertTrue(spoken_button("Fewer Options push button.", "Fewer Options"))
        self.assertFalse(spoken_button("Fewer Options entry", "Fewer Options"))
        self.assertFalse(spoken_button("More Options", "More Options"))

    def test_markup_is_not_speech(self):
        self.assertFalse(spoken_button('<speak><mark name="More Options"/>push button</speak>', "More Options"))
        self.assertFalse(spoken_button('<speak>More Options push button', "More Options"))
