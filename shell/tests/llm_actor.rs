use junior_veecle::features::whisper::LlmActor;
use junior_core::{BodyCommand, Intent, Move, Reply};
use junior_veecle::clients::{ClientError, TextPrompt};
use junior_veecle::features::body::{BodyCommands, BodyTaken};
use junior_veecle::features::junior::{Sleeping, Thinking};
use junior_veecle::features::whisper::TranscribedText;
use veecle_os::runtime::{Reader, Writer};

struct MockTextPrompt {
    reply: Reply,
}

impl TextPrompt for MockTextPrompt {
    fn ask(
        &self,
        _text: &str,
    ) -> impl std::future::Future<Output = Result<Reply, ClientError>> + Send {
        let reply = self.reply.clone();
        async move { Ok(reply) }
    }
}

#[test]
fn llm_actor_forwards_commands_from_client() {
    let mock = MockTextPrompt {
        // A pipeline without Junior's rules: only what the body runs goes out.
        reply: Reply { intents: vec![Intent::Move(Move::Forward { secs: 2.0 }), Intent::Sleep] },
    };

    veecle_os_test::block_on_future(veecle_os_test::execute! {
        store: [TranscribedText, BodyCommands, BodyTaken, Thinking, Sleeping],

        actors: [
            LlmActor<MockTextPrompt>: mock,
        ],

        validation: async |
            mut text_in: Writer<'a, TranscribedText>,
            mut commands_out: Reader<'a, BodyCommands>,
            mut _taken: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
        | {
            text_in.write(TranscribedText { text: "go forward one meter".into(), seq: 1 }).await;

            let seq = commands_out.wait_for_update().await.read_cloned().unwrap();
            assert_eq!(seq.commands, [BodyCommand::Move(Move::Forward { secs: 2.0 })]);
        },
    });
}
