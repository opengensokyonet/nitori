# nitori_buffer

Use a byte quota to bound storage across queues. Record queues copy incoming bytes so they can release the original buffers. Reassembly accepts writes at arbitrary offsets and returns data in order. A separate pool recycles receive blocks after the last slice is released.
