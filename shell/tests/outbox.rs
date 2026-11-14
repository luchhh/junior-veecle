use junior_veecle::outbox::Outbox;

#[test]
fn the_next_value_waits_until_the_reader_took_the_last_one() {
    let mut outbox = Outbox::default();
    outbox.push("a");
    outbox.push("b");

    assert_eq!(outbox.to_write(), Some((1, "a")));
    assert_eq!(outbox.to_write(), None);

    // An old seq doesn't count.
    outbox.taken(0);
    assert_eq!(outbox.to_write(), None);

    outbox.taken(1);
    assert_eq!(outbox.to_write(), Some((2, "b")));
    outbox.taken(2);
    assert_eq!(outbox.to_write(), None);

    outbox.push("c");
    assert_eq!(outbox.to_write(), Some((3, "c")));
}
