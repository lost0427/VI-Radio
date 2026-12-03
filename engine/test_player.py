import unittest
from player import broadcast_position


class BroadcastTest(unittest.TestCase):
    def test_track_and_loop_boundaries(self):
        tracks = [{"duration_ms": 700}, {"duration_ms": 300}]
        for elapsed, position in [(-1, (1, 299)), (0, (0, 0)), (699, (0, 699)),
                                  (700, (1, 0)), (1000, (0, 0)), (8700, (1, 0))]:
            self.assertEqual(broadcast_position(tracks, 9000, 9000 + elapsed), position)
