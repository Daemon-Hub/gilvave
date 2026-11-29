use crate::define_id_type;

define_id_type!(ServerId, uuid::Uuid::new_v4());
define_id_type!(ChannelId, uuid::Uuid::new_v4());
define_id_type!(FileId, uuid::Uuid::new_v4());
