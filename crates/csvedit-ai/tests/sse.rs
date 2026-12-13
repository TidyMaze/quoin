use csvedit_ai::sse::SseDecoder;

#[test]
fn decodes_across_arbitrary_chunk_boundaries_and_crlf() {
    let raw = "event: a\r\ndata: {\"x\":1}\r\n\r\ndata: l1\ndata: l2\n\n: comment\nevent: b\ndata: z\n\n";
    for split in 1..raw.len() {
        let mut d = SseDecoder::default();
        let mut ev = d.push(&raw.as_bytes()[..split]);
        ev.extend(d.push(&raw.as_bytes()[split..]));
        assert_eq!(ev.len(), 3, "split {split}");
        assert_eq!(ev[0].event.as_deref(), Some("a"));
        assert_eq!(ev[0].data, "{\"x\":1}");
        assert_eq!(ev[1].event, None);
        assert_eq!(ev[1].data, "l1\nl2");
        assert_eq!(ev[2].event.as_deref(), Some("b"));
    }
}
