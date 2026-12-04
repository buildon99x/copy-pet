import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location('x11_test_key', Path(__file__).parents[1] / 'scripts/x11_test_key.py')
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class BaseLevelTests(unittest.TestCase):
    def test_modified_duplicate_does_not_replace_a_base_level_key(self):
        self.assertEqual(module.base_keycode([1, 77, 77, 88, 2, 77], 8, 2, 77), 9)

    def test_modified_only_symbol_is_rejected(self):
        with self.assertRaises(RuntimeError):
            module.base_keycode([1, 77, 2, 77], 8, 2, 77)


if __name__ == '__main__':
    unittest.main()
