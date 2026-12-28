//! Reuse actual room, queue and share controls with fictional local data.
//! The preview has no account, socket, picker, capture devices or file choices.
use super::*;
impl Gallery {
    pub(super) fn video_chat(&mut self, ctx: &eg::Context, view: &str) {
        let mut call = crate::voice::Voice::example_video(ctx, view);
        call.start = call
            .start
            .checked_sub(std::time::Duration::from_secs(295))
            .unwrap_or(call.start);
        call.roster = vec![
            json!({"id":2,"username":"Maya"}),
            json!({"id":3,"username":"Kai"}),
            json!({"id":1,"username":"Robin"}),
        ];
        let channel = json!({"id":5,"code":call.code,"category":"Game rooms","name":"game-night",
            "text_enabled":1, "voice_enabled":1,"voiceUsers":call.roster});
        self.app = App {
            connected: true,
            active: channel.clone(),
            channels: vec![
                json!({"id":2,"code":"ac000001","category":"Community","name":"general"}),
                json!({"id":3,"code":"ac000003","category":"Community","name":"meetups","is_calendar":true}),
                channel,
                json!({"id":6,"code":"ac000006","category":"Game rooms","name":"Lounge","text_enabled":0,"voice_enabled":1}),
            ],
            identity: json!({"id":1,"username":"Robin","status":"online"}),
            call: Some(call),
            ..Default::default()
        };
        self.app.nav.members = Some(false);
        self.app.nav.server = "Harbour Club".into();
        self.app.nav.folded = false;
        for (n, (author, text)) in [
            ("Maya", "Let’s try the harbour route this time."),
            ("Kai", "I’ll meet you at the first bridge."),
            ("Robin", "Which way after the lighthouse?"),
            ("Maya", "Stay left, then take the tunnel by the water."),
        ]
        .into_iter()
        .enumerate()
        {
            self.app
                .messages
                .push(json!({"id":n+10,"user_id":([2,3,1,2][n]),"username":author,
                "content":text, "created_at":format!("2026-03-12 18:0{n}:00")}));
        }
    }
    pub(super) fn community(&mut self, name: &str) {
        let channel = json!({"id":5,"code":"ac000002","name":if name=="calendar"{"meetups"}else{"ideas"},
            "is_calendar":name=="calendar","is_forum":name!="calendar","forum_votes":2,"forum_tags":[{"name":"Co-op"},{"name":"Builds"},{"name":"Meetups"}]});
        self.app = App {
            connected: true,
            active: channel.clone(),
            channels: vec![channel],
            identity: json!({"id":1,"username":"Robin"}),
            ..Default::default()
        };
        self.app.nav.members = Some(false);
        self.app.nav.folded = true;
        if name == "calendar" {
            self.app.example_calendar();
            return;
        }
        for (n, (author, title, body, tag, likes, count)) in [
            (
                "Robin",
                "Show us your base",
                "How have you set up your workshop? I need a little inspiration.",
                "Builds",
                8,
                4,
            ),
            (
                "Kai",
                "Sunday afternoon plans",
                "A few of us are meeting up for a walk by the river. Who’s free?",
                "Meetups",
                5,
                3,
            ),
            (
                "Nina",
                "Looking for a builder",
                "We have a spare place in our group for the weekend.",
                "Builds",
                11,
                6,
            ),
            (
                "Alex",
                "Which map should we try next?",
                "I’m torn between the islands and the highlands.",
                "Co-op",
                16,
                8,
            ),
            (
                "Sam",
                "Co-op night on Friday",
                "Let’s start a new world together. Does seven work for everyone?",
                "Co-op",
                9,
                3,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            self.app.messages.push(json!({"id":n+10,"user_id":n+1,"username":author,"title":title,
                "content":body,"tags":[tag],"votes":{"likes":likes,"dislikes":0},
                "created_at":"2026-03-12 18:00:00","thread":{"count":count,"lastReplyId":30+n,"newCount":if n==4{2}else{0}}}));
        }
        if name == "topic" {
            let root = self.app.messages[4].clone();
            self.app.open_thread(&root, None);
            self.app.packet("thread-messages",&json!({"parentId":14,"messages":[
                {"id":32,"thread_id":14,"username":"Nina","user_id":3,"content":"I’m in. I can host this time.","created_at":"2026-03-12 18:03:00"},
                {"id":33,"thread_id":14,"username":"Kai","user_id":2,"content":"Seven works for me too.","created_at":"2026-03-12 18:07:00"},
                {"id":34,"thread_id":14,"username":"Alex","user_id":4,"content":"Is there space for one more?","created_at":"2026-03-12 18:12:00"}
            ]}));
        }
    }
}
